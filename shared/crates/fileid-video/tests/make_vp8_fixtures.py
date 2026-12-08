#!/usr/bin/env python3
"""Usage: python3 -I make_vp8_fixtures.py OUTDIR

Needs ffmpeg with libvpx. Writes WebM files plus the reference YUV that ffmpeg's native VP8 decoder produces,
and the libvpx decoder's YUV for cross-checking.
"""
import os
import shlex
import subprocess
import sys

out = sys.argv[1]
os.makedirs(out, exist_ok=True)
os.chdir(out)

BASE = shlex.split("-c:v libvpx -auto-alt-ref 0 -lag-in-frames 0 -deadline good -cpu-used 2")
REALTIME = shlex.split("-c:v libvpx -auto-alt-ref 0 -lag-in-frames 0 -deadline realtime")


def run(*arguments, stdout=None):
    subprocess.run(arguments, check=True, stdout=stdout)


def source(filter_name, size, seconds):
    return ["-f", "lavfi", "-i", f"{filter_name}=size={size}:rate=10", "-t", str(seconds)]


def gen(name, *arguments):
    print("gen", name, file=sys.stderr)
    for stale in (name, name + ".yuv", name + ".libvpx.yuv"):
        if os.path.exists(stale):
            os.remove(stale)
    run("ffmpeg", "-v", "error", "-y", *arguments, name)
    for decoder, suffix in (("vp8", ".yuv"), ("libvpx", ".libvpx.yuv")):
        run("ffmpeg", "-v", "error", "-y", "-threads", "1", "-cpuflags", "0", "-c:v", decoder, "-i", name, "-an", "-fps_mode", "passthrough",
            "-f", "rawvideo", "-pix_fmt", "yuv420p", name + suffix)
    with open(name + ".size", "w") as f:
        run("ffprobe", "-v", "error", "-select_streams", "v:0", "-show_entries", "stream=width,height",
            "-of", "csv=p=0", name, stdout=f)


def key(*extra):
    return [*BASE, "-g", "1", *extra]


gen("default.webm", *source("testsrc2", "320x180", 2), *BASE, "-g", "5", "-b:v", "400k")
gen("allkey.webm", *source("testsrc2", "320x180", 1), *key("-b:v", "2M"))
gen("hiq.webm", *source("mandelbrot", "320x180", 1), *key("-qmin", "0", "-qmax", "4", "-b:v", "30M"))
gen("hiq_noise.webm", "-f", "lavfi", "-i", "color=c=gray:size=160x96:rate=10:duration=1,noise=alls=90:allf=t",
    *key("-qmin", "0", "-qmax", "2", "-b:v", "40M"))
gen("loq.webm", *source("testsrc2", "320x180", 1), *key("-qmin", "56", "-qmax", "63", "-b:v", "50k"))
gen("midq.webm", *source("rgbtestsrc", "320x180", 1), *key("-qmin", "20", "-qmax", "30", "-b:v", "800k"))
gen("parts8.webm", *source("testsrc2", "320x180", 1), *key("-slices", "8", "-b:v", "1M"))
gen("parts2.webm", *source("smptebars", "320x180", 1), *key("-slices", "2", "-b:v", "500k"))
gen("profile1.webm", *source("testsrc2", "320x180", 1), *key("-profile:v", "1", "-b:v", "600k"))
gen("profile2.webm", *source("testsrc2", "320x180", 1), *key("-profile:v", "2", "-b:v", "600k"))
gen("profile3.webm", *source("mandelbrot", "320x180", 1), *key("-profile:v", "3", "-b:v", "1M"))
gen("sharp5.webm", *source("testsrc2", "320x180", 1), *key("-sharpness", "5", "-b:v", "300k"))
gen("sharp7.webm", *source("mandelbrot", "320x180", 1), *key("-sharpness", "7", "-b:v", "300k"))
gen("odd.webm", *source("testsrc2", "321x181", 1), *key("-b:v", "500k"))
gen("odd2.webm", *source("mandelbrot", "33x17", 1), *key("-b:v", "200k"))
gen("tiny.webm", *source("testsrc2", "16x16", 1), *key("-b:v", "100k"))
gen("tiny2.webm", *source("testsrc2", "2x2", 1), *key("-b:v", "20k"))
gen("wide.webm", *source("testsrc2", "640x32", 1), *key("-b:v", "500k"))
gen("tall.webm", *source("testsrc2", "32x480", 1), *key("-b:v", "500k"))
gen("rt.webm", *source("testsrc2", "320x180", 3), *REALTIME, "-cpu-used", "8", "-g", "10", "-b:v", "150k")
gen("rt_err.webm", *source("mandelbrot", "320x180", 3), *REALTIME, "-cpu-used", "6", "-error-resilient", "1",
    "-g", "10", "-b:v", "100k")
gen("noise_lum.webm", "-f", "lavfi", "-i", "gradients=size=320x180:rate=10:duration=1", *key("-b:v", "1M"))
gen("life.webm", *source("life", "320x180", 1), *key("-b:v", "1M"))
gen("hd.webm", *source("mandelbrot", "1280x720", 1), *key("-b:v", "4M"))
