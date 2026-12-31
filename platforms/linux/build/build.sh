#!/usr/bin/env bash
# FileID Linux — dev build script.
#
# Builds:
#   1. The shared Rust engine (platforms/windows/src/engine/) → Linux binary
#   2. The GTK4 + libadwaita app (platforms/linux/src/app/)
#
# By default stages into platforms/linux/dist/fileid/ with the engine binary placed
# next to the app binary so EngineClient::locate_engine_binary() finds it.
# FILEID_LINUX_LLAMA_DIR=/abs/dir stages a runtime made by build-llama-runtime.sh
# into RuntimeBundles/llama.cpp beside the engine.
# FILEID_LINUX_OWN_LLM=1 enables FileID's in-process backend for supported models.
#
# Requires (Debian/Ubuntu): build-essential libgtk-4-dev libadwaita-1-dev
# Requires (Fedora):        gcc gtk4-devel libadwaita-devel
# Requires (Arch):          base-devel gtk4 libadwaita

set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
PLATFORM_DIR="$(cd "$SCRIPT_DIR/.." && pwd)"
REPO_ROOT="$(cd "$PLATFORM_DIR/../.." && pwd)"
ENGINE_DIR="$REPO_ROOT/platforms/windows/src/engine"
APP_DIR="$PLATFORM_DIR/src/app"
DIST_DIR="${FILEID_LINUX_DIST_DIR:-$PLATFORM_DIR/dist/fileid}"

PROFILE="${PROFILE:-release}"

step()  { printf "\033[36m>> %s\033[0m\n" "$*"; }
ok()    { printf "  \033[32m[OK]\033[0m %s\n" "$*"; }
fail()  { printf "  \033[31m[X]\033[0m %s\n" "$*" >&2; exit 1; }
case "$PROFILE" in
  release) BUILD_ARGS=(--release) ;;
  debug) BUILD_ARGS=() ;;
  *) fail "PROFILE must be release or debug" ;;
esac

ENGINE_TARGET_DIR="${CARGO_TARGET_DIR:-$ENGINE_DIR/target}"
APP_TARGET_DIR="${CARGO_TARGET_DIR:-$PLATFORM_DIR/target}"
[[ "$ENGINE_TARGET_DIR" = /* ]] || ENGINE_TARGET_DIR="$ENGINE_DIR/$ENGINE_TARGET_DIR"
[[ "$APP_TARGET_DIR" = /* ]] || APP_TARGET_DIR="$APP_DIR/$APP_TARGET_DIR"

# Release binaries name their sources fileid/…, cargo/… or ~/…, never this machine's home folder or checkout.
# Debug builds keep absolute paths in their debug info; they never ship, so the gate below skips that check.
PRIVACY_ARGS=(--allow-build-paths)
if [[ "$PROFILE" = release ]]; then
  source "$REPO_ROOT/shared/scripts/remap-paths.sh"
  BUILD_ARGS+=(--config "$FILEID_CARGO_REMAP")
  PRIVACY_ARGS=()
fi

ENGINE_ARGS=("${BUILD_ARGS[@]}")
case "${FILEID_LINUX_OWN_LLM:-0}" in
  0) ;;
  1)
    ENGINE_ARGS+=(--features own-llm)
    if [[ -z "${FILEID_LINUX_LLAMA_DIR:-}" && ( -e "$DIST_DIR/RuntimeBundles" || -L "$DIST_DIR/RuntimeBundles" ) ]]; then
      fail "found a previous runtime bundle; use a fresh FILEID_LINUX_DIST_DIR"
    fi
    ;;
  *) fail "FILEID_LINUX_OWN_LLM must be 0 or 1" ;;
esac

step "Building shared engine ($PROFILE)"
( cd "$ENGINE_DIR" && cargo build --locked "${ENGINE_ARGS[@]}" ) || fail "engine build failed"
ENGINE_BIN="$ENGINE_TARGET_DIR/$PROFILE/FileIDEngine"
[[ -x "$ENGINE_BIN" ]] || fail "engine binary not found at $ENGINE_BIN"
ok  "engine: $ENGINE_BIN"

step "Building GTK app ($PROFILE)"
( cd "$APP_DIR" && cargo build --locked "${BUILD_ARGS[@]}" ) || fail "app build failed"
APP_BIN="$APP_TARGET_DIR/$PROFILE/fileid-linux"
[[ -x "$APP_BIN" ]] || fail "app binary not found at $APP_BIN"
ok  "app: $APP_BIN"

step "Staging into $DIST_DIR"
mkdir -p "$DIST_DIR"
cp -f "$APP_BIN"    "$DIST_DIR/fileid-linux"
cp -f "$ENGINE_BIN" "$DIST_DIR/FileIDEngine"
[[ "$PROFILE" != release ]] || sh "$REPO_ROOT/shared/scripts/strip-release.sh" "$DIST_DIR/fileid-linux" "$DIST_DIR/FileIDEngine" || fail "release binaries are not stripped"
cp -f "$PLATFORM_DIR/data/io.github.fileid.FileID.desktop" "$DIST_DIR/"
FONT_SOURCE="$REPO_ROOT/platforms/apple/app/Sources/FileID/Resources/Fonts"
mkdir -p "$DIST_DIR/fonts"
cp -f "$FONT_SOURCE"/*.ttf "$FONT_SOURCE"/*-OFL.txt "$DIST_DIR/fonts/" || fail "font staging failed"
cp -f "$REPO_ROOT/LICENSE" "$REPO_ROOT/THIRD_PARTY_NOTICES.txt" "$DIST_DIR/" || fail "licence staging failed"
if [[ -n "${FILEID_LINUX_MEDIA_DIR:-}" ]]; then
  [[ "${CI_RELEASE:-}" != "true" ]] || fail "release builds never bundle the FFmpeg/OpenH264 media runtime"
  media_source="$FILEID_LINUX_MEDIA_DIR"
  [[ "$media_source" = /* && -d "$media_source" && ! -L "$media_source" ]] || fail "FILEID_LINUX_MEDIA_DIR must be an absolute regular directory"
  media_source="$(realpath -e "$media_source")"
  [[ -z "$(find "$media_source" -mindepth 1 -type d -print -quit)" ]] || fail "media runtime cannot contain subdirectories"
  while IFS= read -r -d '' link; do
    target="$(readlink "$link")"
    [[ "$target" != */* && -f "$media_source/$target" && "$(realpath -e "$link")" == "$media_source/"* ]] || fail "media runtime contains an external or broken link"
  done < <(find "$media_source" -mindepth 1 -type l -print0)
  while IFS= read -r -d '' entry; do
    case "$(basename "$entry")" in
      ffmpeg|ffprobe|SHA256SUMS|FFmpeg-LGPL-2.1.txt|OpenH264-BSD-2-Clause.txt|BUILD-AND-SOURCE.txt|ffmpeg-9.0.2.tar.xz|ffmpeg-9.0.2.tar.xz.asc|openh264-2.6.0.tar.gz|libavcodec.so*|libavdevice.so*|libavfilter.so*|libavformat.so*|libavutil.so*|libopenh264.so*|libswresample.so*|libswscale.so*) ;;
      *) fail "media runtime contains an unexpected file" ;;
    esac
  done < <(find "$media_source" -mindepth 1 -maxdepth 1 -print0)
  for required in ffmpeg ffprobe SHA256SUMS FFmpeg-LGPL-2.1.txt OpenH264-BSD-2-Clause.txt BUILD-AND-SOURCE.txt ffmpeg-9.0.2.tar.xz openh264-2.6.0.tar.gz; do
    [[ -f "$media_source/$required" ]] || fail "media runtime is missing $required"
  done
  while IFS= read -r line; do
    [[ "$line" =~ ^[0-9a-f]{64}\ \ (\./)?([A-Za-z0-9._-]+)$ ]] || fail "invalid media checksum entry"
    item="${BASH_REMATCH[2]}"
    case "$item" in ffmpeg|ffprobe|libavcodec.so*|libavdevice.so*|libavfilter.so*|libavformat.so*|libavutil.so*|libopenh264.so*|libswresample.so*|libswscale.so*|ffmpeg-9.0.2.tar.xz|openh264-2.6.0.tar.gz) ;; *) fail "unexpected media checksum entry" ;; esac
    [[ -f "$media_source/$item" ]] || fail "media checksum entry is missing its file"
  done < "$media_source/SHA256SUMS"
  for binary in "$media_source"/ffmpeg "$media_source"/ffprobe "$media_source"/lib*.so*; do
    [[ -f "$binary" ]] || continue
    grep -Fq "  $(basename "$binary")" "$media_source/SHA256SUMS" ||
      grep -Fq "  ./$(basename "$binary")" "$media_source/SHA256SUMS" || fail "media binary is not checksummed"
  done
  ( cd "$media_source" && sha256sum --check --status SHA256SUMS ) || fail "media runtime checksum mismatch"
  config="$(LD_LIBRARY_PATH="$media_source" "$media_source/ffmpeg" -version 2>/dev/null)" || fail "media runtime could not start"
  [[ "$config" == *"version 9.0.2"* && "$config" == *"--enable-libopenh264"* && "$config" == *"--disable-network"* && "$config" != *"--enable-gpl"* && "$config" != *"--enable-nonfree"* ]] || fail "media runtime is not the approved LGPL configuration"
  [[ ! -e "$DIST_DIR/media" && ! -L "$DIST_DIR/media" ]] || fail "media staging already exists; use a fresh FILEID_LINUX_DIST_DIR"
  mkdir "$DIST_DIR/media"
  cp -a "$media_source/." "$DIST_DIR/media/"
  ( cd "$DIST_DIR/media" && sha256sum --check --status SHA256SUMS ) || fail "staged media checksum mismatch"
  mapfile -d '' media_binaries < <(find "$DIST_DIR/media" -type f \( -name 'ffmpeg' -o -name 'ffprobe' -o -name '*.so*' \) -print0)
  python3 "$REPO_ROOT/shared/scripts/check_binary_privacy.py" "${media_binaries[@]}" || fail "media privacy gate failed"
fi
if [[ -n "${FILEID_LINUX_LLAMA_DIR:-}" ]]; then
  llama_source="$FILEID_LINUX_LLAMA_DIR"
  [[ "$llama_source" = /* && -d "$llama_source" && ! -L "$llama_source" ]] || fail "FILEID_LINUX_LLAMA_DIR must be an absolute regular directory"
  llama_source="$(realpath -e "$llama_source")"
  [[ -z "$(find "$llama_source" -mindepth 1 -type d -print -quit)" ]] || fail "llama runtime cannot contain subdirectories"
  while IFS= read -r -d '' link; do
    target="$(readlink "$link")"
    [[ "$target" != */* && -f "$llama_source/$target" ]] || fail "llama runtime contains an external or broken link"
  done < <(find "$llama_source" -mindepth 1 -type l -print0)
  for required in llama-server SHA256SUMS LICENSE THIRD-PARTY-NOTICES.txt; do
    [[ -f "$llama_source/$required" ]] || fail "llama runtime is missing $required (build it with build-llama-runtime.sh)"
  done
  ( cd "$llama_source" && sha256sum --check --strict --status SHA256SUMS ) || fail "llama runtime checksum mismatch"
  llama_dest="$DIST_DIR/RuntimeBundles/llama.cpp"
  [[ ! -e "$llama_dest" && ! -L "$llama_dest" ]] || fail "llama runtime staging already exists; use a fresh FILEID_LINUX_DIST_DIR"
  mkdir -p "$llama_dest"
  cp -a "$llama_source/." "$llama_dest/"
  ( cd "$llama_dest" && sha256sum --check --strict --status SHA256SUMS ) || fail "staged llama runtime checksum mismatch"
  mapfile -d '' llama_binaries < <(find "$llama_dest" -type f \( -name 'llama-server' -o -name '*.so*' \) -print0)
  python3 "$REPO_ROOT/shared/scripts/check_binary_privacy.py" "${llama_binaries[@]}" || fail "llama runtime privacy gate failed"
  ok "llama.cpp runtime: $llama_dest"
fi
step "Privacy gate — checking telemetry markers"
python3 "$REPO_ROOT/shared/scripts/check_binary_privacy.py" ${PRIVACY_ARGS[@]+"${PRIVACY_ARGS[@]}"} "$DIST_DIR/fileid-linux" "$DIST_DIR/FileIDEngine" || fail "privacy gate failed"
ok  "privacy gate clean"

step "Done."
echo "Run: $DIST_DIR/fileid-linux"
