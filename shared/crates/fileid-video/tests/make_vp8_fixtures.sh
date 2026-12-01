#!/bin/zsh
# Usage: make_vp8_fixtures.sh OUTDIR. Needs ffmpeg with libvpx. Writes WebM files plus the reference YUV that
# ffmpeg's native VP8 decoder produces, and the libvpx decoder's YUV for cross-checking.
set -e
out=${1:?output dir}
mkdir -p "$out"
cd "$out"
base="-c:v libvpx -auto-alt-ref 0 -lag-in-frames 0 -deadline good -cpu-used 2"

gen() {
  name=$1; shift; echo "gen $name" >&2
  rm -f "$name" "$name.yuv" "$name.libvpx.yuv"
  ffmpeg -v error -y "$@" "$name"
  ffmpeg -v error -y -c:v vp8 -i "$name" -an -fps_mode passthrough -f rawvideo -pix_fmt yuv420p "$name.yuv"
  ffmpeg -v error -y -c:v libvpx -i "$name" -an -fps_mode passthrough -f rawvideo -pix_fmt yuv420p "$name.libvpx.yuv"
  ffprobe -v error -select_streams v:0 -show_entries stream=width,height -of csv=p=0 "$name" > "$name.size"
}
src() { echo -f lavfi -i "$1=size=${2}:rate=10" -t $3; }

gen default.webm $(src testsrc2 320x180 2) $=base -g 5 -b:v 400k
gen allkey.webm $(src testsrc2 320x180 1) $=base -g 1 -b:v 2M
gen hiq.webm $(src mandelbrot 320x180 1) $=base -g 1 -qmin 0 -qmax 4 -b:v 30M
gen hiq_noise.webm -f lavfi -i "color=c=gray:size=160x96:rate=10:duration=1,noise=alls=90:allf=t" $=base -g 1 -qmin 0 -qmax 2 -b:v 40M
gen loq.webm $(src testsrc2 320x180 1) $=base -g 1 -qmin 56 -qmax 63 -b:v 50k
gen midq.webm $(src rgbtestsrc 320x180 1) $=base -g 1 -qmin 20 -qmax 30 -b:v 800k
gen parts8.webm $(src testsrc2 320x180 1) $=base -g 1 -slices 8 -b:v 1M
gen parts2.webm $(src smptebars 320x180 1) $=base -g 1 -slices 2 -b:v 500k
gen profile1.webm $(src testsrc2 320x180 1) $=base -g 1 -profile:v 1 -b:v 600k
gen profile2.webm $(src testsrc2 320x180 1) $=base -g 1 -profile:v 2 -b:v 600k
gen profile3.webm $(src mandelbrot 320x180 1) $=base -g 1 -profile:v 3 -b:v 1M
gen sharp5.webm $(src testsrc2 320x180 1) $=base -g 1 -sharpness 5 -b:v 300k
gen sharp7.webm $(src mandelbrot 320x180 1) $=base -g 1 -sharpness 7 -b:v 300k
gen odd.webm $(src testsrc2 321x181 1) $=base -g 1 -b:v 500k
gen odd2.webm $(src mandelbrot 33x17 1) $=base -g 1 -b:v 200k
gen tiny.webm $(src testsrc2 16x16 1) $=base -g 1 -b:v 100k
gen tiny2.webm $(src testsrc2 2x2 1) $=base -g 1 -b:v 20k
gen wide.webm $(src testsrc2 640x32 1) $=base -g 1 -b:v 500k
gen tall.webm $(src testsrc2 32x480 1) $=base -g 1 -b:v 500k
gen rt.webm $(src testsrc2 320x180 3) -c:v libvpx -auto-alt-ref 0 -lag-in-frames 0 -deadline realtime -cpu-used 8 -g 10 -b:v 150k
gen rt_err.webm $(src mandelbrot 320x180 3) -c:v libvpx -auto-alt-ref 0 -lag-in-frames 0 -deadline realtime -cpu-used 6 -error-resilient 1 -g 10 -b:v 100k
gen noise_lum.webm -f lavfi -i "gradients=size=320x180:rate=10:duration=1" $=base -g 1 -b:v 1M
gen life.webm $(src life 320x180 1) $=base -g 1 -b:v 1M
gen hd.webm $(src mandelbrot 1280x720 1) $=base -g 1 -b:v 4M
