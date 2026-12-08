#!/usr/bin/env python3
"""Usage: python3 -I make_vp9_fixtures.py OUTDIR

Needs ffmpeg with libvpx-vp9. Writes WebM files plus the reference YUV that ffmpeg's native VP9 decoder
produces (8-bit files as yuv420p, 10-bit files as yuv420p10le) and the libvpx decoder's YUV for cross-checking.
"""
import os
import shlex
import subprocess
import sys

out = sys.argv[1]
os.makedirs(out, exist_ok=True)
os.chdir(out)

BASE = shlex.split("-c:v libvpx-vp9 -auto-alt-ref 0 -lag-in-frames 0 -deadline good -cpu-used 2")
REALTIME = shlex.split("-c:v libvpx-vp9 -auto-alt-ref 0 -lag-in-frames 0 -deadline realtime")


def run(*arguments, stdout=None):
    subprocess.run(arguments, check=True, stdout=stdout)


def source(filter_name, size, seconds):
    return ["-f", "lavfi", "-i", f"{filter_name}=size={size}:rate=10", "-t", str(seconds)]


def gen(name, *arguments, pix_fmt="yuv420p"):
    print("gen", name, file=sys.stderr)
    for stale in (name, name + ".yuv", name + ".libvpx.yuv"):
        if os.path.exists(stale):
            os.remove(stale)
    run("ffmpeg", "-v", "error", "-y", *arguments, "-pix_fmt", pix_fmt, name)
    for decoder, suffix in (("vp9", ".yuv"), ("libvpx-vp9", ".libvpx.yuv")):
        run("ffmpeg", "-v", "error", "-y", "-c:v", decoder, "-i", name, "-an", "-fps_mode", "passthrough",
            "-f", "rawvideo", "-pix_fmt", pix_fmt, name + suffix)
    with open(name + ".size", "w") as f:
        run("ffprobe", "-v", "error", "-select_streams", "v:0", "-show_entries", "stream=width,height",
            "-of", "csv=p=0", name, stdout=f)


def key(*extra):
    return [*BASE, "-g", "1", *extra]


gen("allkey.webm", *source("testsrc2", "320x180", 1), *key("-b:v", "2M"))
gen("default.webm", *source("testsrc2", "320x180", 2), *BASE, "-g", "5", "-b:v", "400k")
gen("hiq.webm", *source("mandelbrot", "320x180", 1), *key("-crf", "4", "-b:v", "0"))
gen("hiq_noise.webm", "-f", "lavfi", "-i", "color=c=gray:size=160x96:rate=10:duration=1,noise=alls=90:allf=t",
    *key("-crf", "6", "-b:v", "0"))
gen("loq.webm", *source("testsrc2", "320x180", 1), *key("-crf", "60", "-b:v", "0"))
gen("midq.webm", *source("rgbtestsrc", "320x180", 1), *key("-crf", "30", "-b:v", "0"))
gen("lossless.webm", *source("mandelbrot", "320x180", 1), *key("-lossless", "1"))
gen("lossless_noise.webm", "-f", "lavfi", "-i", "color=c=gray:size=96x64:rate=10:duration=1,noise=alls=60:allf=t",
    *key("-lossless", "1"))
gen("sharp3.webm", *source("testsrc2", "320x180", 1), *key("-sharpness", "3", "-crf", "40", "-b:v", "0"))
gen("sharp7.webm", *source("mandelbrot", "320x180", 1), *key("-sharpness", "7", "-crf", "45", "-b:v", "0"))
gen("aq1.webm", *source("testsrc2", "320x180", 1), *key("-aq-mode", "1", "-crf", "35", "-b:v", "0"))
gen("aq2.webm", *source("mandelbrot", "320x180", 1), *key("-aq-mode", "2", "-crf", "35", "-b:v", "0"))
gen("aq3.webm", *source("testsrc2", "320x180", 2), *REALTIME, "-aq-mode", "3", "-g", "10", "-b:v", "300k",
    "-cpu-used", "6")
gen("odd.webm", *source("testsrc2", "321x181", 1), *key("-crf", "30", "-b:v", "0"))
gen("odd2.webm", *source("mandelbrot", "33x17", 1), *key("-crf", "25", "-b:v", "0"))
gen("odd3.webm", *source("testsrc2", "77x203", 1), *key("-crf", "35", "-b:v", "0"))
gen("odd4.webm", *source("rgbtestsrc", "199x99", 1), *key("-crf", "20", "-b:v", "0"))
gen("size8.webm", *source("testsrc2", "8x8", 1), *key("-crf", "20", "-b:v", "0"))
gen("size1.webm", *source("testsrc2", "64x64", 1), "-vf", "scale=1:1", *key("-crf", "20", "-b:v", "0"))
gen("size3x5.webm", *source("testsrc2", "64x64", 1), "-vf", "scale=3:5", *key("-crf", "20", "-b:v", "0"))
gen("size17.webm", *source("testsrc2", "17x16", 1), *key("-crf", "20", "-b:v", "0"))
gen("wide.webm", *source("testsrc2", "640x32", 1), *key("-crf", "30", "-b:v", "0"))
gen("tall.webm", *source("testsrc2", "32x480", 1), *key("-crf", "30", "-b:v", "0"))
gen("hd.webm", *source("mandelbrot", "1280x720", 1), *key("-crf", "34", "-b:v", "0"))
gen("tiles2.webm", *source("testsrc2", "1024x256", 1), *key("-tile-columns", "1", "-crf", "34", "-b:v", "0"))
gen("tiles4.webm", *source("mandelbrot", "1280x360", 1), *key("-tile-columns", "2", "-crf", "34", "-b:v", "0"))
gen("tiles_odd.webm", *source("testsrc2", "1111x203", 1), *key("-tile-columns", "2", "-crf", "34", "-b:v", "0"))
gen("tile_rows.webm", *source("testsrc2", "640x540", 1), *key("-tile-rows", "2", "-tile-columns", "0", "-crf", "34",
    "-b:v", "0"))
gen("tile_rows_cols.webm", *source("mandelbrot", "640x540", 1), *key("-tile-rows", "1", "-threads", "1", "-crf", "34",
    "-b:v", "0"))
gen("speed0.webm", *source("rgbtestsrc", "320x180", 1), *key("-cpu-used", "0", "-crf", "33", "-b:v", "0"))
gen("rt.webm", *source("testsrc2", "320x180", 3), *REALTIME, "-cpu-used", "8", "-g", "10", "-b:v", "150k")
gen("rt_err.webm", *source("mandelbrot", "320x180", 3), *REALTIME, "-cpu-used", "6", "-error-resilient", "1",
    "-g", "10", "-b:v", "100k")
gen("gradient.webm", "-f", "lavfi", "-i", "gradients=size=320x180:rate=10:duration=1", *key("-b:v", "1M"))
gen("life.webm", *source("life", "320x180", 1), *key("-crf", "28", "-b:v", "0"))
gen("p10.webm", *source("testsrc2", "320x180", 1), *key("-profile:v", "2", "-crf", "30",
    "-b:v", "0"), pix_fmt="yuv420p10le")
gen("p10_odd.webm", *source("mandelbrot", "201x99", 1), *key("-profile:v", "2", "-crf",
    "20", "-b:v", "0"), pix_fmt="yuv420p10le")
gen("p10_lossless.webm", *source("testsrc2", "96x64", 1), *key("-profile:v", "2", "-pix_fmt", "yuv420p10le",
    "-lossless", "1"), pix_fmt="yuv420p10le")
