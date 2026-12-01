#!/usr/bin/env bash
# Builds the llama.cpp runtime (llama-server + ggml backends) that Linux
# packages ship for Deep Analyze, speech and chat generation.
#
# Offline: the caller supplies the pinned source archive (Flatpak sources,
# build-appimage.sh, or CI fetch it). This script never downloads anything; it
# verifies the archive, the files the FileID patch touches, and the vendored
# license sources against pinned SHA-256 sums before building.
#
# Usage:
#   build-llama-runtime.sh --archive /abs/llama.cpp-b12774.tar.gz \
#     --output /abs/empty/dir [--vulkan] [--jobs N]
set -euo pipefail

readonly LLAMA_BUILD=12774
readonly LLAMA_COMMIT=171527522610996f5f0acf12334e185156ca8f44
readonly LLAMA_ARCHIVE_URL="https://codeload.github.com/ggml-org/llama.cpp/tar.gz/${LLAMA_COMMIT}"
readonly LLAMA_ARCHIVE_SHA256=00fe7d900aac2906edb7fee0a11c7255709f72c022ac1ba54a58984562eaf60c

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
PATCH_FILE="${SCRIPT_DIR}/patches/llama-b${LLAMA_BUILD}-no-outbound.patch"

fail() { echo "build-llama-runtime: $*" >&2; exit 1; }
usage() {
  echo "Usage: build-llama-runtime.sh --archive ABSOLUTE_TARBALL --output ABSOLUTE_EMPTY_DIR [--vulkan] [--jobs N]" >&2
  echo "Pinned source: ${LLAMA_ARCHIVE_URL} (sha256 ${LLAMA_ARCHIVE_SHA256})" >&2
  exit 2
}

archive=""
output=""
vulkan=OFF
jobs="$(nproc 2>/dev/null || echo 2)"
while [ "$#" -gt 0 ]; do
  case "$1" in
    --archive) [ "$#" -ge 2 ] || usage; archive="$2"; shift 2 ;;
    --output) [ "$#" -ge 2 ] || usage; output="$2"; shift 2 ;;
    --vulkan) vulkan=ON; shift ;;
    --jobs) [ "$#" -ge 2 ] || usage; jobs="$2"; shift 2 ;;
    *) usage ;;
  esac
done
[ -n "$archive" ] && [ -n "$output" ] || usage
[[ "$archive" = /* && "$output" = /* ]] || fail "--archive and --output must be absolute"
[[ "$jobs" =~ ^[1-9][0-9]*$ ]] || fail "--jobs must be a positive integer"
[ "$(uname -s)" = Linux ] || fail "Linux only"
for tool in cmake ninja c++ patch sha256sum tar; do
  command -v "$tool" >/dev/null || fail "missing build tool: $tool"
done
[ -f "$archive" ] && [ ! -L "$archive" ] || fail "source archive is not a regular file: $archive"
if [ -e "$output" ] || [ -L "$output" ]; then
  [ -d "$output" ] && [ ! -L "$output" ] && [ -z "$(ls -A "$output")" ] || fail "--output must be a new or empty directory"
fi

printf '%s  %s\n' "$LLAMA_ARCHIVE_SHA256" "$archive" | sha256sum --check --status ||
  fail "source archive does not match the pinned llama.cpp b${LLAMA_BUILD} SHA-256"

work="$(mktemp -d "${TMPDIR:-/tmp}/fileid-llama.XXXXXX")"
trap 'rm -rf "$work"' EXIT
src="$work/src"
build="$work/build"
mkdir "$src"
tar -xzf "$archive" -C "$src" --strip-components=1 --no-same-owner --no-same-permissions

( cd "$src" && sha256sum --check --strict --quiet ) <<'EOF' || fail "upstream source does not match pinned file hashes"
94f29bbed6a22c35b992c5c6ebf0e7c92f13b836b90f36f461c9cf2f0f1d010d  LICENSE
4b45cbe16d7b71b89ae6127e26e0d90a029198ca5e958ad8e3d0b8bbed364d8b  vendor/cpp-httplib/LICENSE
c0d068392ea65358b798b8c165103560f06e9e3b38c4ab4e2d8810a7b931af86  licenses/LICENSE-jsonhpp
deb4f18c9ca21b751a1323019031c94c0bf5ca1d2929ef5913cc56f00aab6e91  vendor/stb/stb_image.h
6b376c7fbb1352ba1e0e432ab66069b335ea9405e45cb6c30b97ef0f3c9c3e0e  vendor/miniaudio/miniaudio.h
ddec448cb93c2a5096f914a5b796f707dcf0a9e91591ca13000d210200160cb1  vendor/sheredom/subprocess.h
34631284470d996050de00c9b9af6c12b51da04f4d39f9e3a2bf2777bd1adc67  common/http.h
b031c76b9b899bc532f2896011694bbf8b1a48950fbc0bcf1be4ac37f999036e  tools/server/server-models.cpp
5c2a33f6ca133a5a2b2d11fccf44cc732db5ed28509b8e8d248c6d60bf0e6578  vendor/cpp-httplib/httplib.cpp
EOF

patch -d "$src" -p1 -F0 -N -t -i "$PATCH_FILE" >/dev/null || fail "no-outbound patch did not apply cleanly"
( cd "$src" && sha256sum --check --strict --quiet ) <<'EOF' || fail "patched source does not match pinned file hashes"
1210a4208b518a0543ddaf4fd75766dfa321f9242f25f23e5c63371ec120bfdc  common/http.h
51df55680a482d5c7441d9a44256cb7799b8086e2109ba08c7a973e64a5df3d6  tools/server/server-models.cpp
4528f81db46b774d0bf3634fd8212f6f87ffcf3dc5b83aae04ef7e13df47754c  vendor/cpp-httplib/httplib.cpp
EOF

options=(
  -DCMAKE_BUILD_TYPE=Release
  -DBUILD_SHARED_LIBS=ON
  "-DCMAKE_INSTALL_RPATH=\$ORIGIN"
  -DCMAKE_BUILD_WITH_INSTALL_RPATH=ON
  -DGGML_NATIVE=OFF
  -DGGML_BACKEND_DL=ON
  -DGGML_CPU_ALL_VARIANTS=ON
  -DGGML_OPENMP=OFF
  -DGGML_CPU_KLEIDIAI=OFF
  -DGGML_RPC=OFF
  -DGGML_CUDA=OFF
  "-DGGML_VULKAN=${vulkan}"
  -DLLAMA_BUILD_NUMBER="${LLAMA_BUILD}"
  -DLLAMA_BUILD_COMMIT="${LLAMA_COMMIT}"
  -DLLAMA_BUILD_TESTS=OFF
  -DLLAMA_BUILD_EXAMPLES=OFF
  -DLLAMA_BUILD_TOOLS=ON
  -DLLAMA_BUILD_SERVER=ON
  -DLLAMA_BUILD_UI=OFF
  -DLLAMA_USE_PREBUILT_UI=OFF
  -DLLAMA_LLGUIDANCE=OFF
  -DLLAMA_OPENSSL=OFF
  -DLLAMA_BUILD_BORINGSSL=OFF
  -DLLAMA_BUILD_LIBRESSL=OFF
  -DFETCHCONTENT_FULLY_DISCONNECTED=ON
)
cmake -S "$src" -B "$build" -G Ninja "${options[@]}"

for option in "${options[@]}"; do
  [[ "$option" == -D*=* ]] || continue
  key="${option#-D}"; key="${key%%=*}"
  value="${option#*=}"
  grep -Eq "^${key}:[A-Z]+=${value//\$/\\\$}\$" "$build/CMakeCache.txt" ||
    fail "configured cache does not hold ${key}=${value}"
done
if grep -Eq 'ui-download\.cmake|download-models\.cmake|llguidance_ext|KleidiAI_Download|_deps/(boringssl|libressl)' "$build/build.ninja"; then
  fail "build graph contains a download step"
fi

mapfile -t backends < <(ninja -C "$build" -t targets all | sed -n -E 's/^(ggml-cpu-[A-Za-z0-9_.]+|ggml-vulkan): phony$/\1/p' | sort -u)
cpu_variants=0
for target in "${backends[@]}"; do [[ "$target" == ggml-cpu-* ]] && cpu_variants=$((cpu_variants + 1)); done
[ "$cpu_variants" -gt 0 ] || fail "no CPU backend variants were configured"
if [ "$vulkan" = ON ]; then
  printf '%s\n' "${backends[@]}" | grep -qx ggml-vulkan || fail "Vulkan backend target missing"
fi
cmake --build "$build" --parallel "$jobs" --target llama-server "${backends[@]}"

mkdir -p "$output"
cp -P "$build/bin/llama-server" "$output/"
for library in "$build"/bin/lib*.so*; do
  cp -P "$library" "$output/"
done
[ -x "$output/llama-server" ] || fail "llama-server was not built"
compgen -G "$output/libggml-cpu-*.so" >/dev/null || fail "CPU backend libraries were not built"
if [ "$vulkan" = ON ]; then
  [ -f "$output/libggml-vulkan.so" ] || fail "Vulkan backend library was not built"
fi

cp "$src/LICENSE" "$output/LICENSE"
{
  echo "FileID bundles llama.cpp b${LLAMA_BUILD} (commit ${LLAMA_COMMIT}) as llama-server and its ggml libraries."
  echo "Source: ${LLAMA_ARCHIVE_URL}"
  echo "Archive SHA-256: ${LLAMA_ARCHIVE_SHA256}"
  echo "Built by FileID's platforms/linux/build/build-llama-runtime.sh with backends: CPU$([ "$vulkan" = ON ] && echo ', Vulkan')."
  echo "FileID applies platforms/linux/build/patches/llama-b${LLAMA_BUILD}-no-outbound.patch, which disables"
  echo "outbound HTTP clients (model download, remote media and router proxy). The loopback inference server remains."
  echo
  echo "==== llama.cpp and ggml (MIT) ===="
  cat "$src/LICENSE"
  echo
  echo "==== cpp-httplib (MIT), vendor/cpp-httplib ===="
  cat "$src/vendor/cpp-httplib/LICENSE"
  echo
  echo "==== nlohmann/json (MIT), vendor/nlohmann ===="
  cat "$src/licenses/LICENSE-jsonhpp"
  echo
  echo "==== stb_image (MIT or public domain), vendor/stb ===="
  sed -n '/^This software is available under 2 licenses/,/^\*\//p' "$src/vendor/stb/stb_image.h"
  echo
  echo "==== miniaudio (public domain or MIT No Attribution), vendor/miniaudio ===="
  sed -n '/^This software is available as a choice of the following licenses/,/^\*\//p' "$src/vendor/miniaudio/miniaudio.h"
  echo
  echo "==== sheredom/subprocess.h (Unlicense), vendor/sheredom ===="
  sed -n '1,/unlicense\.org/p' "$src/vendor/sheredom/subprocess.h"
} > "$output/THIRD-PARTY-NOTICES.txt"

version="$("$output/llama-server" --version 2>&1)" || fail "llama-server --version failed"
[[ "$version" == *"(build ${LLAMA_BUILD}, commit ${LLAMA_COMMIT})"* ]] || fail "unexpected llama-server version: $version"

(
  cd "$output"
  find . -maxdepth 1 -type f -printf '%P\n' | LC_ALL=C sort | xargs sha256sum > "$work/SHA256SUMS"
  mv "$work/SHA256SUMS" SHA256SUMS
  sha256sum --check --strict --quiet SHA256SUMS
)
echo "Staged llama.cpp b${LLAMA_BUILD} runtime (Vulkan ${vulkan}) in ${output}"
