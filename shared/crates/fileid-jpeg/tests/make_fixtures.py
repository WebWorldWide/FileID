#!/usr/bin/env python3
"""Regenerates tests/data with libjpeg-turbo's cjpeg and ImageMagick. Run once; the outputs are committed."""
import os, subprocess, sys

out = os.path.join(os.path.dirname(os.path.abspath(__file__)), "data")
os.makedirs(out, exist_ok=True)


def run(*args, stdin=None):
    return subprocess.run(args, check=True, input=stdin, capture_output=True).stdout


def source(w, h, seed, kind):
    if kind == "noise":
        spec = ["-seed", str(seed), "-size", f"{w}x{h}", "plasma:fractal"]
    else:
        spec = ["-size", f"{w}x{h}", "gradient:red-blue", "-seed", str(seed), "+noise", "Gaussian", "-attenuate", "0.3"]
    return run("magick", *spec, "-depth", "8", "ppm:-")


cases = [
    ("tiny1x1", 1, 1, ["-sample", "2x2"]),
    ("w7h13_420", 7, 13, ["-sample", "2x2"]),
    ("w16h16_420", 16, 16, ["-sample", "2x2"]),
    ("w17h33_444", 17, 33, ["-sample", "1x1"]),
    ("w17h33_422", 17, 33, ["-sample", "2x1"]),
    ("w17h33_440", 17, 33, ["-sample", "1x2"]),
    ("w17h33_411", 17, 33, ["-sample", "4x1"]),
    ("w100h75_420", 100, 75, ["-sample", "2x2"]),
    ("w100h75_420_prog", 100, 75, ["-sample", "2x2", "-progressive"]),
    ("w100h75_444_prog", 100, 75, ["-sample", "1x1", "-progressive"]),
    ("w100h75_422_prog_q10", 100, 75, ["-sample", "2x1", "-progressive", "-quality", "10"]),
    ("w100h75_420_rst", 100, 75, ["-sample", "2x2", "-restart", "3"]),
    ("w100h75_420_rstrows", 100, 75, ["-sample", "2x2", "-restart", "2B"]),
    ("w100h75_420_prog_rst", 100, 75, ["-sample", "2x2", "-progressive", "-restart", "4"]),
    ("w100h75_420_opt", 100, 75, ["-sample", "2x2", "-optimize", "-quality", "95"]),
    ("w100h75_gray", 100, 75, ["-grayscale"]),
    ("w100h75_gray_prog", 100, 75, ["-grayscale", "-progressive"]),
    ("w257h129_420_q98", 257, 129, ["-sample", "2x2", "-quality", "98"]),
    ("w257h129_420_q5", 257, 129, ["-sample", "2x2", "-quality", "5"]),
    ("w257h129_420_prog_q98", 257, 129, ["-sample", "2x2", "-progressive", "-quality", "98"]),
    ("w640h480_420", 640, 480, ["-sample", "2x2", "-quality", "85"]),
    ("w640h480_420_prog", 640, 480, ["-sample", "2x2", "-progressive", "-quality", "85"]),
    ("w640h480_444", 640, 480, ["-sample", "1x1", "-quality", "92"]),
    ("w1x300_420", 1, 300, ["-sample", "2x2"]),
    ("w300x1_420", 300, 1, ["-sample", "2x2"]),
    ("w2x2_420", 2, 2, ["-sample", "2x2"]),
]
for name, w, h, opts in cases:
    kind = "noise" if "q98" in name or "q5" in name else "photo"
    ppm = source(w, h, len(name), kind)
    data = run("cjpeg", *opts, stdin=ppm)
    open(os.path.join(out, name + ".jpg"), "wb").write(data)

ppm = source(120, 90, 3, "photo")
cmyk = run("magick", "ppm:-", "-colorspace", "CMYK", "-quality", "85", "jpg:-", stdin=ppm)
open(os.path.join(out, "w120h90_cmyk.jpg"), "wb").write(cmyk)
rgbjpg = run("magick", "ppm:-", "-quality", "85", "-sampling-factor", "1x1", "-colorspace", "sRGB", "jpg:-", stdin=ppm)
open(os.path.join(out, "w120h90_ycbcr_magick.jpg"), "wb").write(rgbjpg)
print("ok", len(os.listdir(out)))
