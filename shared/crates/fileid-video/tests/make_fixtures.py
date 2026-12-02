#!/usr/bin/env python3
"""Usage: python3 -I make_fixtures.py OUTDIR

Writes the container and codec fixtures the demuxer tests compare against ffprobe, plus reference YUV and RGB
output from ffmpeg. Needs ffmpeg and ffprobe with libx264, libx265, libvpx, libvpx-vp9 and libsvtav1.
"""
import os
import shlex
import subprocess
import sys

out = sys.argv[1]
os.makedirs(out, exist_ok=True)
os.chdir(out)

VIDEO = ["-f", "lavfi", "-i", "testsrc2=size=320x180:rate=15:duration=3"]
AUDIO = ["-f", "lavfi", "-i", "sine=frequency=440:duration=3"]
VP8 = shlex.split("-c:v libvpx -g 15 -b:v 400k -deadline good -cpu-used 4")
H264 = ["-c:v", "libx264", "-pix_fmt", "yuv420p"]
HEVC = ["-c:v", "libx265", "-pix_fmt", "yuv420p", "-x265-params", "keyint=15:log-level=error"]
VP9 = shlex.split("-c:v libvpx-vp9 -g 15 -b:v 300k")
AV1 = shlex.split("-c:v libsvtav1 -g 15 -pix_fmt yuv420p")
MJPEG = shlex.split("-c:v mjpeg -q:v 3")


def run(*arguments, stdout=None):
    subprocess.run(arguments, check=True, stdout=stdout)


def capture(*arguments):
    return subprocess.run(arguments, check=True, capture_output=True, text=True).stdout


def odd(size, seconds):
    return ["-f", "lavfi", "-i", f"testsrc2=size={size}:rate=15:duration={seconds}"]


def gen(name, *arguments):
    print("gen", name, file=sys.stderr)
    if os.path.exists(name):
        os.remove(name)
    run("ffmpeg", "-v", "error", "-y", *arguments, name)
    probe = capture("ffprobe", "-v", "error", "-select_streams", "v:0", "-show_entries",
                    "stream=codec_name,width,height,duration", "-of", "default=nw=1", name)
    container = capture("ffprobe", "-v", "error", "-show_entries", "format=duration", "-of", "default=nw=1", name)
    with open(name + ".probe", "w") as f:
        f.write(probe + "".join("format_" + line + "\n" for line in container.splitlines()))
    with open(name + ".packets", "w") as f:
        run("ffprobe", "-v", "error", "-select_streams", "v:0", "-show_packets", "-show_entries",
            "packet=pts_time,size,flags,data_hash", "-show_data_hash", "crc32", "-of", "compact", name, stdout=f)


def raw(name, pixel_format, suffix):
    run("ffmpeg", "-v", "error", "-y", "-i", name, "-an", "-f", "rawvideo", "-pix_fmt", pixel_format, f"{name}.{suffix}")


gen("h264.mp4", *VIDEO, *H264, "-g", "15")
gen("h264_faststart.mp4", *VIDEO, *H264, "-g", "15", "-movflags", "+faststart")
gen("h264_audio.mp4", *VIDEO, *AUDIO, *H264, "-g", "15", "-c:a", "aac", "-shortest")
gen("h264_nob.mp4", *VIDEO, *H264, "-g", "15", "-bf", "0")
gen("h264_bframes.mp4", *VIDEO, *H264, "-g", "15", "-bf", "4", "-b_strategy", "2")
gen("h264_frag.mp4", *VIDEO, *H264, "-g", "15", "-movflags", "+frag_keyframe+empty_moov+default_base_moof")
gen("h264_frag_audio.mp4", *VIDEO, *AUDIO, *H264, "-g", "15", "-c:a", "aac", "-shortest", "-movflags", "+frag_keyframe+empty_moov")
gen("h264_trim.mp4", *VIDEO, *H264, "-g", "15", "-bf", "2", "-vf", "trim=start_frame=7,setpts=PTS-STARTPTS")
gen("h264_offset.mp4", "-itsoffset", "1", *VIDEO, *H264, "-g", "15")
gen("h264_long_gop.mp4", *VIDEO, *H264, *shlex.split("-g 200 -keyint_min 200 -sc_threshold 0"))
gen("h264.mov", *VIDEO, *H264, "-g", "15")
gen("h264_odd.mp4", *odd("322x182", 2), *H264, "-g", "10")
gen("hevc.mp4", *VIDEO, *HEVC, "-tag:v", "hvc1")
gen("hevc.mkv", *VIDEO, *HEVC)
gen("vp9.mp4", *VIDEO, *VP9)
gen("av1.mp4", *VIDEO, *AV1)
gen("mpeg4.mp4", *VIDEO, "-c:v", "mpeg4", "-g", "15")
gen("mjpeg.mov", *VIDEO, *MJPEG)
gen("h264.mkv", *VIDEO, *H264, "-g", "15")
gen("h264_audio.mkv", *VIDEO, *AUDIO, *H264, "-g", "15", "-c:a", "libopus", "-shortest")
gen("h264_live.mkv", *VIDEO, *H264, "-g", "15", "-f", "matroska", "-live", "1")
gen("h264_bframes.mkv", *VIDEO, *H264, "-g", "15", "-bf", "4")
gen("vp8.mkv", *VIDEO, *VP8)
gen("vp9.mkv", *VIDEO, *VP9)
gen("av1.mkv", *VIDEO, *AV1)
gen("mjpeg.mkv", *VIDEO, *MJPEG)
gen("vp8.webm", *VIDEO, *VP8)
gen("vp8_audio.webm", *VIDEO, *AUDIO, *VP8, "-c:a", "libopus", "-shortest")
gen("vp8_live.webm", *VIDEO, *VP8, "-f", "webm", "-live", "1")
gen("vp9.webm", *VIDEO, *VP9)
gen("av1.webm", *VIDEO, *AV1)
gen("vp8_odd.webm", *odd("321x179", 2), *VP8)
gen("mjpeg.avi", *VIDEO, *MJPEG)
gen("mjpeg_stdhuff.avi", *VIDEO, *MJPEG, "-huffman", "default")
gen("mjpeg_audio.avi", *VIDEO, *AUDIO, *MJPEG, "-c:a", "pcm_s16le", "-shortest")
gen("mjpeg_odd.avi", *odd("321x179", 2), *MJPEG, "-pix_fmt", "yuvj422p")
gen("h264.avi", *VIDEO, *H264, "-g", "15")
gen("mpeg4.avi", *VIDEO, "-c:v", "mpeg4", "-g", "15")
gen("h264.ts", *VIDEO, *H264, "-g", "15")
gen("h264_audio.ts", *VIDEO, *AUDIO, *H264, "-g", "15", "-c:a", "aac", "-shortest")
gen("h264_bframes.ts", *VIDEO, *H264, "-g", "15", "-bf", "4")
gen("hevc.ts", *VIDEO, *HEVC)
gen("mpeg2.ts", *VIDEO, "-c:v", "mpeg2video", "-g", "15")
gen("mpeg2.mpg", *VIDEO, "-c:v", "mpeg2video", "-g", "15", "-f", "mpegts")

for name in ["vp8.mkv", "vp8.webm", "vp8_audio.webm", "vp8_odd.webm", "vp8_live.webm"]:
    raw(name, "yuv420p", "yuv")
for name in ["mjpeg.mov", "mjpeg.mkv", "mjpeg.avi", "mjpeg_audio.avi"]:
    raw(name, "yuvj420p", "yuv")
    raw(name, "rgb24", "rgb")
raw("mjpeg_odd.avi", "yuvj422p", "yuv")
raw("mjpeg_odd.avi", "rgb24", "rgb")
