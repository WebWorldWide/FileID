#!/bin/sh
# Generates the benchmark's 720p fixtures (5 s, 25 fps, test pattern) with ffmpeg into $1.
set -e
out="$1"
mkdir -p "$out"
src="testsrc2=size=1280x720:rate=25:duration=5"
ffmpeg -v error -y -f lavfi -i "$src" -c:v libx264 -pix_fmt yuv420p -g 25 -movflags +faststart "$out/h264_720.mp4"
ffmpeg -v error -y -f lavfi -i "$src" -c:v libx264 -pix_fmt yuv420p -g 25 "$out/h264_720.mkv"
ffmpeg -v error -y -f lavfi -i "$src" -c:v libx264 -pix_fmt yuv420p -g 25 -f mpegts "$out/h264_720.ts"
ffmpeg -v error -y -f lavfi -i "$src" -c:v mjpeg -q:v 3 -pix_fmt yuvj420p "$out/mjpeg_720.avi"
ffmpeg -v error -y -f lavfi -i "$src" -c:v libvpx -b:v 2M -g 25 -deadline realtime -cpu-used 8 "$out/vp8_720.webm"
