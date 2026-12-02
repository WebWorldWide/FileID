#!/usr/bin/env python3
"""Generates the benchmark's 720p fixtures (5 s, 25 fps, test pattern) with ffmpeg into DIR.

H.264 comes from the Apple VideoToolbox encoder, so the fixtures need no GPL encoder.

usage: make-video-fixtures.py DIR
"""
import subprocess, sys
from pathlib import Path

out = Path(sys.argv[1])
out.mkdir(parents=True, exist_ok=True)
source = "testsrc2=size=1280x720:rate=25:duration=5"
h264 = ["-c:v", "h264_videotoolbox", "-b:v", "4M", "-pix_fmt", "yuv420p", "-g", "25"]
jobs = {
    "h264_720.mp4": [*h264, "-movflags", "+faststart"],
    "h264_720.mkv": h264,
    "h264_720.ts": [*h264, "-f", "mpegts"],
    "mjpeg_720.avi": ["-c:v", "mjpeg", "-q:v", "3", "-pix_fmt", "yuvj420p"],
    "vp8_720.webm": ["-c:v", "libvpx", "-b:v", "2M", "-g", "25", "-deadline", "realtime", "-cpu-used", "8"],
}
for name, encoder in jobs.items():
    subprocess.run(["ffmpeg", "-v", "error", "-y", "-f", "lavfi", "-i", source, *encoder, str(out / name)], check=True)
