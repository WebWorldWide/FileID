#!/usr/bin/env python3
"""Fail when a shipped binary contains a known telemetry endpoint marker or an absolute build path.

Release builds remap the checkout, Cargo, rustup and home folders (shared/scripts/remap-paths.sh and
remap-paths.ps1), so a home folder, a Cargo registry path or this checkout's path in a binary means a build
skipped that and would publish the builder's user name and folders. `--allow-build-paths` skips this check
for debug builds, which never ship and keep such paths in their debug info.

On Windows it also fails when ONNX Runtime's ETW provider joins Microsoft's
telemetry provider group, which Windows' diagnostic-data service collects.
Only ONNX Runtime builds made with `--use_telemetry` (Microsoft's NuGet
packages and GitHub release zips) do that. Other providers in the group are
listed as notes, not failures.

`--ort-runtime LIB` also loads an ONNX Runtime shared library the way FileID's
engines do (ORT_DISABLE_TELEMETRY=1, no CI variables, network blocked where the
OS allows it) and fails if creating an environment leaves any file in a
throwaway home folder. Official ONNX Runtime builds from 1.29 on queue
telemetry there before uploading it.
"""

from __future__ import annotations

import argparse
import os
import re
import shutil
import subprocess
import sys
import tempfile
from pathlib import Path


FORBIDDEN = (
    b"sentry.io",
    b"io.sentry",
    b"applicationinsights",
    b"applicationinsights.azure.com",
    b"googletagmanager",
    b"google-analytics.com",
    b"segment.io",
    b"segment.com",
    b"mixpanel.com",
    b"amplitude.com",
    b"posthog.com",
    b"datadoghq",
    b"bugsnag",
    b"rollbar.com",
    b"honeycomb.io",
    b"newrelic.com",
    b"raygun.io",
    b"firebase",
    b"firebaseio.com",
    b"appcenter.ms",
    b"in.appcenter.ms",
    b"crashpad",
    b"breakpad",
    # Microsoft's 1DS uploader, as compiled into official ONNX Runtime builds
    # from 1.29 on. "telemetry flush" and "DeviceId:" are not markers: they
    # appear in ONNX Runtime builds that carry no uploader at all.
    b"mobile.events.data.microsoft.com",
    b"onecollector",
    b"microsoft/developertools/.onnxruntime",
)

# Paths as rustc, clang and MSVC write them: a home folder with a file or folder in it, or a Cargo or rustup home.
# "/Users/Edit" (ASP.NET help text) has nothing after the name and is not a hit. Every check starts with a
# literal so the scan stays fast on large publish folders.
MACOS_HOME_PATTERN = re.compile(rb"/Users/[^/\\\x00-\x20\"'*<>|]+/")
WINDOWS_HOME_PATTERN = re.compile(rb":[\\/]+users[\\/]+[^\\/\x00-\x20\"'*<>|]+[\\/]")  # lower-cased text
BUILD_PATH_MARKERS = (
    ("the CI runner's home folder", (b"/home/runner/",)),
    ("a Cargo home", (b"/.cargo/registry/", b"\\.cargo\\registry\\", b"/.cargo/git/", b"\\.cargo\\git\\")),
    ("a rustup toolchain", (b"/.rustup/toolchains/", b"\\.rustup\\toolchains\\")),
)

LIBRARY_SUFFIXES = {".exe", ".dll", ".dylib", ".so"}

# A TraceLogging provider's metadata is: UINT16 total size, NUL-terminated
# name, then traits. One group trait is UINT16 19, type 1, and the group GUID;
# this is {4f50731a-89cf-4782-b3e0-dce8c90476ba}, Microsoft's telemetry group.
TELEMETRY_GROUP_TRAIT = b"\x13\x00\x01" + bytes.fromhex("1a73504fcf898247b3e0dce8c90476ba")
ORT_TELEMETRY_PROVIDER = "Microsoft.ML.ONNXRuntime"

# Variables ONNX Runtime reads to suppress telemetry on CI machines. The
# behaviour check drops them so only FileID's own setting is tested.
ORT_CI_VARIABLES = (
    "CI", "TF_BUILD", "GITHUB_ACTIONS", "GITLAB_CI", "CIRCLECI", "TRAVIS", "JENKINS_URL",
    "CODEBUILD_BUILD_ID", "BUILDKITE", "TEAMCITY_VERSION", "APPVEYOR", "BITBUCKET_BUILD_NUMBER",
    "SYSTEM_TEAMFOUNDATIONCOLLECTIONURI", "ORT_RUNNING_UNIT_TESTS",
)

# Creates and releases one environment through the stable C API table
# (CreateEnv = 3, DisableTelemetryEvents = 6, ReleaseEnv = 92 since API 1).
ORT_PROBE = r"""
import ctypes, os, sys
library = sys.argv[1]
if hasattr(os, "add_dll_directory"):
    os.add_dll_directory(os.path.dirname(os.path.abspath(library)))
ort = ctypes.CDLL(library)
get_base = ort.OrtGetApiBase
get_base.restype = ctypes.c_void_p
base = get_base()
pointer = ctypes.sizeof(ctypes.c_void_p)
get_api = ctypes.CFUNCTYPE(ctypes.c_void_p, ctypes.c_uint32)(ctypes.c_void_p.from_address(base).value)
api = get_api(1)
def entry(index, restype, *argtypes):
    return ctypes.CFUNCTYPE(restype, *argtypes)(ctypes.c_void_p.from_address(api + index * pointer).value)
create_env = entry(3, ctypes.c_void_p, ctypes.c_int, ctypes.c_char_p, ctypes.POINTER(ctypes.c_void_p))
disable_telemetry = entry(6, ctypes.c_void_p, ctypes.c_void_p)
release_env = entry(92, None, ctypes.c_void_p)
env = ctypes.c_void_p()
if create_env(3, b"fileid-privacy-check", ctypes.byref(env)):
    sys.exit("CreateEnv failed")
disable_telemetry(env)
release_env(env)
"""

MACOS_DENY_NETWORK = "(version 1)(allow default)(deny network-outbound)(deny network-bind)"


def resolve_binary_paths(paths: list[Path]) -> tuple[list[Path], list[str]]:
    binaries: list[Path] = []
    failures: list[str] = []
    for path in paths:
        if path.is_file():
            binaries.append(path)
        elif path.is_dir():
            discovered = sorted(
                candidate
                for candidate in path.rglob("*")
                if candidate.is_file()
                and (candidate.suffix.lower() in LIBRARY_SUFFIXES or ".so." in candidate.name.lower())
            )
            if discovered:
                binaries.extend(discovered)
            else:
                failures.append(f"no EXE/DLL/dylib/so binaries found under: {path}")
        else:
            failures.append(f"missing binary: {path}")
    return list(dict.fromkeys(binaries)), failures


def telemetry_group_providers(data: bytes) -> list[str]:
    """Names of the TraceLogging providers in `data` that join Microsoft's telemetry group."""
    names: list[str] = []
    start = data.find(TELEMETRY_GROUP_TRAIT)
    while start != -1:
        end = start - 1
        begin = end
        while begin > 0 and 0x20 <= data[begin - 1] < 0x7F:
            begin -= 1
        name = data[begin:end]
        declared = int.from_bytes(data[begin - 2:begin], "little") if begin >= 2 else -1
        if end > begin and data[end] == 0 and declared == 2 + len(name) + 1 + len(TELEMETRY_GROUP_TRAIT):
            names.append(name.decode("ascii"))
        start = data.find(TELEMETRY_GROUP_TRAIT, start + 1)
    return list(dict.fromkeys(names))


def local_build_paths(folders: tuple[Path, ...] | None = None) -> list[bytes]:
    """Lower-case markers for this machine's home folder and checkout, each followed by either separator."""
    if folders is None:
        folders = (Path.home(), Path(__file__).resolve().parents[2])
    markers: list[bytes] = []
    for folder in folders:
        if not folder.is_absolute() or len(folder.parts) < 2:
            continue
        text = str(folder).rstrip("/\\").lower()
        for body in (text, text.replace("\\", "/"), text.replace("/", "\\")):
            for separator in ("/", "\\"):
                markers.append((body + separator).encode("utf-8", "surrogateescape"))
    return list(dict.fromkeys(markers))


def build_path_hits(raw: bytes, local_markers: list[bytes]) -> list[str]:
    """The absolute build paths in `raw`, as bytes or as UTF-16 text at either byte alignment."""
    views = (raw, raw[0::2], raw[1::2])
    lowered = [view.lower() for view in views]
    hits: list[str] = []
    for view in views:
        if match := MACOS_HOME_PATTERN.search(view):
            hits.append(f"a macOS home folder ({match.group().decode('ascii', 'replace')})")
            break
    for view in lowered:
        match = next((found for found in WINDOWS_HOME_PATTERN.finditer(view)
                      if found.start() > 0 and 0x61 <= view[found.start() - 1] <= 0x7A), None)
        if match:
            drive = chr(view[match.start() - 1])
            hits.append(f"a Windows home folder ({drive}{match.group().decode('ascii', 'replace')})")
            break
    for name, markers in BUILD_PATH_MARKERS:
        marker = next((marker for marker in markers if any(marker in view for view in lowered)), None)
        if marker:
            hits.append(f"{name} ({marker.decode('ascii')})")
    for marker in local_markers:
        if any(marker in view for view in lowered):
            hits.append(f"this machine's folder {marker[:-1].decode('utf-8', 'replace')}")
    return list(dict.fromkeys(hits))


def scan_binary_paths(
    paths: list[Path], notes: list[str] | None = None, *, build_paths: bool = True,
    local_markers: list[bytes] | None = None,
) -> list[str]:
    failures: list[str] = []
    if build_paths and local_markers is None:
        local_markers = local_build_paths()
    for path in paths:
        raw = path.read_bytes()
        data = raw.lower()
        for marker in FORBIDDEN:
            text = marker.decode("ascii")
            variants = (marker, text.encode("utf-16le"), text.encode("utf-16be"))
            if any(variant in data for variant in variants):
                failures.append(f"{path}: {text}")
        if build_paths:
            failures.extend(f"{path}: absolute build path, {hit}" for hit in build_path_hits(raw, local_markers or []))
        for provider in telemetry_group_providers(raw):
            if provider == ORT_TELEMETRY_PROVIDER:
                failures.append(
                    f"{path}: ONNX Runtime ETW provider joins Microsoft's telemetry group "
                    "(a --use_telemetry build)"
                )
            elif notes is not None:
                notes.append(f"{path}: TraceLogging provider {provider} joins Microsoft's telemetry group")
    return failures


def scan(paths: list[Path], *, build_paths: bool = True, local_markers: list[bytes] | None = None) -> list[str]:
    binaries, failures = resolve_binary_paths(paths)
    failures.extend(scan_binary_paths(binaries, build_paths=build_paths, local_markers=local_markers))
    return failures


def check_ort_runtime(library: Path, *, fileid_environment: bool = True, timeout: float = 60) -> list[str]:
    """Load `library` with FileID's ONNX Runtime settings in a child process
    whose home folders are empty temporaries; report every file it leaves there."""
    if not library.is_file():
        return [f"missing ONNX Runtime library: {library}"]
    with tempfile.TemporaryDirectory(prefix="fileid-ort-privacy-") as directory:
        root = Path(directory)
        homes = {name: root / name for name in ("home", "xdg-cache", "local-app-data", "roaming-app-data")}
        for folder in (*homes.values(), root / "tmp"):
            folder.mkdir()
        env = {key: value for key, value in os.environ.items() if key in ("PATH", "SYSTEMROOT", "WINDIR")}
        env.update({
            "HOME": str(homes["home"]), "CFFIXED_USER_HOME": str(homes["home"]), "USERPROFILE": str(homes["home"]),
            "XDG_CACHE_HOME": str(homes["xdg-cache"]), "LOCALAPPDATA": str(homes["local-app-data"]),
            "APPDATA": str(homes["roaming-app-data"]), "TMPDIR": str(root / "tmp"), "TEMP": str(root / "tmp"),
            "TMP": str(root / "tmp"), "HTTPS_PROXY": "http://127.0.0.1:9", "HTTP_PROXY": "http://127.0.0.1:9",
            "ALL_PROXY": "http://127.0.0.1:9", "NO_PROXY": "",
        })
        for variable in ORT_CI_VARIABLES:
            env.pop(variable, None)
        if fileid_environment:
            env["ORT_DISABLE_TELEMETRY"] = "1"
        command = [sys.executable, "-I", "-c", ORT_PROBE, str(library.resolve())]
        if sys.platform == "darwin" and shutil.which("sandbox-exec"):
            command = ["sandbox-exec", "-p", MACOS_DENY_NETWORK, *command]
        try:
            result = subprocess.run(command, env=env, capture_output=True, text=True, timeout=timeout, check=False)
        except subprocess.TimeoutExpired:
            return [f"{library}: ONNX Runtime probe timed out"]
        if result.returncode != 0:
            detail = (result.stderr.strip().splitlines() or ["no output"])[-1]
            return [f"{library}: could not create an ONNX Runtime environment ({detail})"]
        return [
            f"{library}: ONNX Runtime wrote {path.relative_to(root).as_posix()}"
            for folder in homes.values()
            for path in sorted(folder.rglob("*"))
            if path.is_file()
        ]


def main() -> int:
    parser = argparse.ArgumentParser()
    parser.add_argument("binary", nargs="*", type=Path)
    parser.add_argument("--ort-runtime", action="append", default=[], type=Path, metavar="LIB",
                        help="also load this ONNX Runtime library with FileID's settings and fail on any telemetry state")
    parser.add_argument("--allow-build-paths", action="store_true",
                        help="skip the absolute-build-path check (debug builds, which never ship)")
    args = parser.parse_args()
    if not args.binary and not args.ort_runtime:
        parser.error("nothing to check")

    binaries, failures = resolve_binary_paths(args.binary + args.ort_runtime)
    notes: list[str] = []
    failures.extend(scan_binary_paths(binaries, notes, build_paths=not args.allow_build_paths))
    for library in args.ort_runtime:
        failures.extend(check_ort_runtime(library))
    for note in notes:
        print(f"Note: {note}")
    if failures:
        print("Telemetry markers or build paths found in shipped binaries:")
        for failure in failures:
            print(f"  {failure}")
        return 1
    checked = f" (+{len(args.ort_runtime)} ONNX Runtime load check(s))" if args.ort_runtime else ""
    paths = " (build paths not checked)" if args.allow_build_paths else ""
    print(f"Privacy scan clean: {len(binaries)} binary/binaries{checked}{paths}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
