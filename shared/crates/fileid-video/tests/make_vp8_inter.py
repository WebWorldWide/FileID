#!/usr/bin/env python3
"""Usage: python3 -I make_vp8_inter.py OUTDIR

Needs ffmpeg with libvpx. Writes WebM clips with inter frames at several sizes, partition counts and
profiles, plus the YUV that ffmpeg's native VP8 decoder produces for every shown frame.
"""
import os
import shlex
import subprocess
import sys

out = sys.argv[1]
os.makedirs(out, exist_ok=True)
os.chdir(out)

BASE = shlex.split("-c:v libvpx -auto-alt-ref 0 -lag-in-frames 0 -deadline good -cpu-used 1")
REALTIME = shlex.split("-c:v libvpx -auto-alt-ref 0 -lag-in-frames 0 -deadline realtime")
ALTREF = shlex.split("-c:v libvpx -auto-alt-ref 1 -lag-in-frames 16 -arnr-maxframes 4 -deadline good -cpu-used 1")


def run(*arguments, stdout=None):
    subprocess.run(arguments, check=True, stdout=stdout)


def source(filter_name, size, seconds, rate=15, post=""):
    return ["-f", "lavfi", "-i", f"{filter_name}=size={size}:rate={rate}{post}", "-t", str(seconds)]


def encode_two_pass(name, arguments):
    """libvpx only plans alternate-reference frames with two-pass rate control."""
    log = name + ".pass"
    run("ffmpeg", "-v", "error", "-y", *arguments, "-pass", "1", "-passlogfile", log, "-f", "null", os.devnull)
    run("ffmpeg", "-v", "error", "-y", *arguments, "-pass", "2", "-passlogfile", log, name)
    for stale in os.listdir("."):
        if stale.startswith(log):
            os.remove(stale)


def gen(name, *arguments, two_pass=False):
    print("gen", name, file=sys.stderr)
    for stale in (name, name + ".yuv"):
        if os.path.exists(stale):
            os.remove(stale)
    if two_pass:
        encode_two_pass(name, arguments)
    else:
        run("ffmpeg", "-v", "error", "-y", *arguments, name)
    run("ffmpeg", "-v", "error", "-y", "-threads", "1", "-cpuflags", "0", "-c:v", "vp8", "-i", name, "-an", "-fps_mode", "passthrough",
        "-f", "rawvideo", "-pix_fmt", "yuv420p", name + ".yuv")
    with open(name + ".size", "w") as f:
        run("ffprobe", "-v", "error", "-select_streams", "v:0", "-show_entries", "stream=width,height",
            "-of", "csv=p=0", name, stdout=f)


MOTION = "testsrc2"
PAN = "mandelbrot"

gen("p0_320.webm", *source(MOTION, "320x180", 3), *BASE, "-g", "30", "-b:v", "400k")
gen("p0_odd.webm", *source(MOTION, "321x181", 3), *BASE, "-g", "30", "-b:v", "300k")
gen("p0_tiny_odd.webm", *source(PAN, "33x17", 3), *BASE, "-g", "30", "-b:v", "60k")
gen("p0_16.webm", *source(MOTION, "16x16", 3), *BASE, "-g", "30", "-b:v", "40k")
gen("p0_wide.webm", *source(MOTION, "641x33", 3), *BASE, "-g", "30", "-b:v", "300k")
gen("p0_tall.webm", *source(MOTION, "35x481", 3), *BASE, "-g", "30", "-b:v", "300k")
gen("p0_noise.webm", "-f", "lavfi", "-i", "color=c=gray:size=176x144:rate=15:duration=2,noise=alls=40:allf=t",
    *BASE, "-g", "30", "-b:v", "3M")
gen("p0_life.webm", *source("life", "200x120", 3), *BASE, "-g", "30", "-b:v", "800k")
gen("p0_parts2.webm", *source(MOTION, "320x180", 2), *BASE, "-g", "30", "-slices", "2", "-b:v", "500k")
gen("p0_parts4.webm", *source(MOTION, "321x181", 2), *BASE, "-g", "30", "-slices", "4", "-b:v", "500k")
gen("p0_parts8.webm", *source(PAN, "320x240", 2), *BASE, "-g", "30", "-slices", "8", "-b:v", "800k")
gen("p0_sharp.webm", *source(MOTION, "240x136", 2), *BASE, "-g", "30", "-sharpness", "6", "-b:v", "250k")
gen("p0_lowq.webm", *source(MOTION, "240x136", 2), *BASE, "-g", "30", "-qmin", "0", "-qmax", "6", "-b:v", "20M")
gen("p0_highq.webm", *source(MOTION, "240x136", 2), *BASE, "-g", "30", "-qmin", "50", "-qmax", "63", "-b:v", "30k")
gen("p0_static.webm", *source(MOTION, "240x136", 2), *BASE, "-g", "30", "-static-thresh", "800", "-b:v", "200k")
gen("p0_rt.webm", *source(MOTION, "320x180", 3), *REALTIME, "-cpu-used", "8", "-g", "60", "-b:v", "150k")
gen("p0_rt_err.webm", *source(PAN, "320x180", 3), *REALTIME, "-cpu-used", "6", "-error-resilient", "1",
    "-g", "60", "-b:v", "100k")
gen("p0_altref.webm", *source(MOTION, "320x180", 4), *ALTREF, "-g", "60", "-b:v", "300k", two_pass=True)
gen("p0_altref_odd.webm", *source(PAN, "99x75", 4), *ALTREF, "-g", "60", "-b:v", "100k", two_pass=True)
gen("p0_pan.webm", "-f", "lavfi", "-i",
    "testsrc2=size=320x180:rate=15,scroll=horizontal=0.04:vertical=0.025", "-t", "3", *BASE, "-g", "45",
    "-b:v", "500k")
gen("p0_fast.webm", "-f", "lavfi", "-i",
    "testsrc2=size=160x96:rate=15,scroll=horizontal=0.3:vertical=-0.2", "-t", "2", *BASE, "-g", "45",
    "-b:v", "1M")
gen("p0_rotate.webm", "-f", "lavfi", "-i",
    "testsrc2=size=200x200:rate=15,rotate=a=t*0.8:c=black", "-t", "3", *BASE, "-g", "45", "-b:v", "600k")
gen("p0_zoom.webm", "-f", "lavfi", "-i",
    "mandelbrot=size=256x144:rate=15", "-t", "3", *BASE, "-g", "45", "-b:v", "600k")
for profile in (1, 2, 3):
    gen(f"p{profile}_320.webm", *source(MOTION, "320x180", 2), *BASE, "-g", "30", "-profile:v", str(profile),
        "-b:v", "400k")
    gen(f"p{profile}_odd.webm", *source(PAN, "99x75", 2), *BASE, "-g", "30", "-profile:v", str(profile),
        "-b:v", "200k")
    gen(f"p{profile}_parts.webm", *source(MOTION, "321x181", 2), *BASE, "-g", "30", "-profile:v", str(profile),
        "-slices", "4", "-b:v", "400k")
gen("hd.webm", *source(MOTION, "1280x720", 1), *BASE, "-g", "30", "-cpu-used", "4", "-b:v", "3M")
