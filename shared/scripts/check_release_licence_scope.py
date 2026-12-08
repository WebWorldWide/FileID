#!/usr/bin/env python3
"""Release licence scope: no FFmpeg, OpenH264 or pdfium in a release artifact, no SF Symbols outside Apple.

FFmpeg and OpenH264 stay out of every shipped package because their codecs need patent
clearance (a self-built OpenH264 carries no Cisco patent grant). They may appear only in the
dev-only recipes listed in DEV_ONLY, and each of those must refuse a release build.
pdfium is gone: the engine draws PDF pages with the OS (PDFKit, Windows.Data.Pdf), so no recipe,
shipped Cargo manifest or lockfile may name it except the packaging guards that refuse it.
SF Symbols are licensed for Apple platforms only, so the Windows, Linux, packaging and website
trees must hold no SF Symbol asset.
"""
from __future__ import annotations

import re
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]

CODEC_TOKEN = re.compile(r"ffmpeg|ffprobe|openh264|libx264|libavcodec|libavformat|FILEID_LINUX_MEDIA_DIR|stage-media", re.I)
GPL_CONFIGURE = re.compile(r"--enable-(gpl|nonfree|libx264|libx265|version3)", re.I)

RELEASE_RECIPES = (
    ".github/workflows/*.yml",
    "packaging/**/*",
    "platforms/linux/build/*.sh",
    "platforms/windows/build/*.ps1",
    "platforms/windows/installer/**/*.wxs",
    "platforms/windows/installer/**/*.wixproj",
    "platforms/windows/store/*",
    "platforms/apple/scripts/*",
)

DEV_ONLY = {
    "platforms/linux/build/build.sh": "CI_RELEASE",
    "platforms/windows/build/build-all.ps1": "CI_RELEASE",
    "platforms/windows/build/stage-media.ps1": "CI_RELEASE",
}

FIXTURE_GENERATORS = {
    "shared/crates/fileid-video/tests/common/mod.rs",
    "shared/crates/fileid-video/tests/make_fixtures.py",
}

PDFIUM = re.compile(r"pdfium", re.I)
PDFIUM_SCOPE = (
    "scripts/*",
    "platforms/windows/src/engine/Cargo.toml",
    "platforms/windows/src/engine/Cargo.lock",
    "platforms/cli/Cargo.toml",
    "platforms/cli/Cargo.lock",
    "platforms/tui/Cargo.toml",
    "platforms/tui/Cargo.lock",
    "platforms/linux/Cargo.lock",
    "platforms/linux/src/app/Cargo.toml",
)
PDFIUM_GUARDS = {
    "platforms/windows/build/publish-bundle.ps1": "pdfium must not ship",
    "platforms/windows/build/verify-store-package.ps1": "The package carries pdfium",
    "platforms/windows/installer/FileID.Msi/FileID.Msi.wixproj": "pdfium must not ship",
}

SYSTEM_PACKAGE_HINT = re.compile(r"^\s*'ffmpeg: ")

NON_APPLE_TREES = ("platforms/windows", "platforms/linux", "packaging", "website", "platforms/cli", "platforms/tui")
ASSET_SUFFIXES = {".svg", ".png", ".pdf", ".xaml", ".symbolset", ".json", ".xml"}
SF_SYMBOL_NAME = re.compile(r"^[a-z0-9]+(\.[a-z0-9]+)+\.(svg|png|pdf)$")
SF_SYMBOL_TEXT = re.compile(r"SF Symbols|\.symbolset|com\.apple\.SFSymbols|SF Pro Symbols", re.I)
GENERATED_DIRS = {".git", "target", "node_modules", "bin", "obj", "dist"}


def tracked(patterns: tuple[str, ...]) -> list[Path]:
    found: set[Path] = set()
    for pattern in patterns:
        found.update(path for path in ROOT.glob(pattern) if path.is_file())
    return sorted(found)


def codec_failures(root: Path = ROOT) -> list[str]:
    failures: list[str] = []
    for path in tracked(RELEASE_RECIPES):
        relative = path.relative_to(ROOT).as_posix()
        if GENERATED_DIRS & set(path.relative_to(ROOT).parts[:-1]):
            continue
        text = path.read_text(encoding="utf-8", errors="replace")
        guard = DEV_ONLY.get(relative)
        for number, line in enumerate(text.splitlines(), 1):
            if guard is None and GPL_CONFIGURE.search(line):
                failures.append(f"{relative}:{number}: GPL or non-free FFmpeg configure flag in a release recipe")
            if CODEC_TOKEN.search(line):
                if guard is not None or SYSTEM_PACKAGE_HINT.match(line):
                    continue
                failures.append(f"{relative}:{number}: release recipe references FFmpeg/OpenH264 ({line.strip()[:80]})")
        if guard is not None and guard not in text:
            failures.append(f"{relative}: stages the media runtime but has no {guard} refusal")
    return failures


def pdfium_failures() -> list[str]:
    failures: list[str] = []
    for relative, refusal in PDFIUM_GUARDS.items():
        path = ROOT / relative
        if path.is_file() and refusal not in path.read_text(encoding="utf-8", errors="replace"):
            failures.append(f"{relative}: no longer refuses pdfium ({refusal!r} is missing)")
    for path in tracked(RELEASE_RECIPES + PDFIUM_SCOPE):
        relative = path.relative_to(ROOT).as_posix()
        if relative in PDFIUM_GUARDS or GENERATED_DIRS & set(path.relative_to(ROOT).parts[:-1]):
            continue
        for number, line in enumerate(path.read_text(encoding="utf-8", errors="replace").splitlines(), 1):
            if PDFIUM.search(line):
                failures.append(f"{relative}:{number}: names pdfium, which no FileID build ships ({line.strip()[:80]})")
    return failures


def fixture_failures() -> list[str]:
    failures: list[str] = []
    suffixes = {".rs", ".py", ".json", ".cs", ".swift", ".sh", ".ps1", ".yml", ".yaml", ".toml"}
    this = Path(__file__).resolve()
    for path in sorted(ROOT.rglob("*")):
        parts = set(path.relative_to(ROOT).parts)
        if not path.is_file() or path.suffix not in suffixes or GENERATED_DIRS & parts or path.resolve() == this:
            continue
        if path.name == "test_check_release_licence_scope.py":
            continue
        if path.relative_to(ROOT).as_posix() in FIXTURE_GENERATORS:
            continue
        text = path.read_text(encoding="utf-8", errors="replace")
        if re.search(r"libx264|libx265", text):
            failures.append(f"{path.relative_to(ROOT).as_posix()}: names libx264 or libx265, which no FileID build uses")
    return failures


def symbol_failures() -> list[str]:
    failures: list[str] = []
    for tree in NON_APPLE_TREES:
        base = ROOT / tree
        if not base.is_dir():
            continue
        for path in sorted(base.rglob("*")):
            relative = path.relative_to(ROOT)
            if not path.is_file() or GENERATED_DIRS & set(relative.parts[:-1]):
                continue
            if path.suffix.lower() == ".symbolset" or SF_SYMBOL_NAME.match(path.name):
                failures.append(f"{relative.as_posix()}: looks like an SF Symbol asset outside the Apple platform")
            elif path.suffix.lower() in {".svg", ".xaml"} and SF_SYMBOL_TEXT.search(path.read_text(encoding="utf-8", errors="replace")):
                failures.append(f"{relative.as_posix()}: mentions SF Symbols; they may not ship outside Apple platforms")
    return failures


def main() -> int:
    failures = codec_failures() + pdfium_failures() + fixture_failures() + symbol_failures()
    if failures:
        print("Release licence scope policy failed:")
        for failure in failures:
            print(f"  {failure}")
        return 1
    print("Release licence scope policy passed")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
