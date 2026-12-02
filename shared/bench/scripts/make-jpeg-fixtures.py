#!/usr/bin/env python3
"""Builds the JPEG benchmark set in DIR: generated 24 MP and 12 MP photographs (libjpeg-turbo's cjpeg and ImageMagick)
plus copies of the README assets, the repository camera JPEG and, when given, a spread of real photographs.

Real photographs are taken from the optional PHOTO_DIR arguments, copied read-only (never modified), at most two per
distinct pixel size so the set stays small.

usage: make-jpeg-fixtures.py DIR [PHOTO_DIR ...]
"""
import os, shutil, subprocess, sys
from pathlib import Path

out = Path(sys.argv[1])
out.mkdir(parents=True, exist_ok=True)
repo = Path(__file__).resolve().parents[3]


def run(*args, stdin=None):
    return subprocess.run(args, check=True, input=stdin, capture_output=True).stdout


def photo_source(w, h, seed):
    return run("magick", "-seed", str(seed), "-size", f"{w}x{h}", "plasma:fractal", "-attenuate", "0.15", "+noise", "Gaussian", "-depth", "8", "ppm:-")


big = photo_source(6000, 4000, 5)
for name, opts in {
    "gen_24mp_420_q90.jpg": ["-quality", "90", "-sample", "2x2"],
    "gen_24mp_420_q90_progressive.jpg": ["-quality", "90", "-sample", "2x2", "-progressive"],
    "gen_24mp_444_q92.jpg": ["-quality", "92", "-sample", "1x1"],
    "gen_24mp_420_q75_restart.jpg": ["-quality", "75", "-sample", "2x2", "-restart", "64"],
}.items():
    (out / name).write_bytes(run("cjpeg", *opts, stdin=big))
mid = run("magick", "ppm:-", "-resize", "4032x3024!", "-depth", "8", "ppm:-", stdin=big)
(out / "gen_12mp_420_q85.jpg").write_bytes(run("cjpeg", "-quality", "85", "-sample", "2x2", stdin=mid))
(out / "gen_12mp_gray_q85.jpg").write_bytes(run("cjpeg", "-quality", "85", "-grayscale", stdin=mid))

for src in [*(repo / "shared/docs/assets/readme").glob("hero.jpg"), *(repo / "shared/test-corpus/conformance-media").glob("camera.jpg")]:
    shutil.copy2(src, out / f"repo_{src.name}")

seen = {}
for photo_dir in sys.argv[2:]:
    for path in sorted(Path(photo_dir).rglob("*.jpg")):
        size = subprocess.run(["sips", "-g", "pixelWidth", "-g", "pixelHeight", str(path)], capture_output=True, text=True).stdout.split()
        key = (size[2], size[4]) if len(size) >= 5 else None
        if key and seen.get(key, 0) < 2 and path.stat().st_size > 500_000:
            seen[key] = seen.get(key, 0) + 1
            shutil.copyfile(path, out / f"photo_{key[0]}x{key[1]}_{seen[key]}.jpg")
print(sorted(os.listdir(out)))
