#!/bin/zsh
# Usage: make_fixtures.sh OUTDIR. Needs ffmpeg and ffprobe with libx264, libx265, libvpx, libvpx-vp9, libsvtav1.
set -e
out=${1:?output dir}
mkdir -p "$out"
cd "$out"
V="testsrc2=size=320x180:rate=15:duration=3"
A="sine=frequency=440:duration=3"
vp8="-c:v libvpx -g 15 -b:v 400k -deadline good -cpu-used 4"

gen() {
  name=$1; shift; echo "gen $name" >&2
  rm -f "$name"
  ffmpeg -v error -y "$@" "$name"
  ffprobe -v error -select_streams v:0 -show_entries stream=codec_name,width,height,duration -of default=nw=1 "$name" > "$name.probe"
  ffprobe -v error -show_entries format=duration -of default=nw=1 "$name" | sed 's/^/format_/' >> "$name.probe"
  ffprobe -v error -select_streams v:0 -show_packets -show_entries packet=pts_time,size,flags,data_hash -show_data_hash crc32 -of compact "$name" > "$name.packets"
}
vid() { echo -f lavfi -i "$V"; }
aud() { echo -f lavfi -i "$A"; }
ref() {
  ffmpeg -v error -y -i "$1" -an -f rawvideo -pix_fmt "$2" "$1.yuv"
}

gen h264.mp4 $(vid) -c:v libx264 -pix_fmt yuv420p -g 15
gen h264_faststart.mp4 $(vid) -c:v libx264 -pix_fmt yuv420p -g 15 -movflags +faststart
gen h264_audio.mp4 $(vid) $(aud) -c:v libx264 -pix_fmt yuv420p -g 15 -c:a aac -shortest
gen h264_nob.mp4 $(vid) -c:v libx264 -pix_fmt yuv420p -g 15 -bf 0
gen h264_bframes.mp4 $(vid) -c:v libx264 -pix_fmt yuv420p -g 15 -bf 4 -b_strategy 2
gen h264_frag.mp4 $(vid) -c:v libx264 -pix_fmt yuv420p -g 15 -movflags +frag_keyframe+empty_moov+default_base_moof
gen h264_frag_audio.mp4 $(vid) $(aud) -c:v libx264 -pix_fmt yuv420p -g 15 -c:a aac -shortest -movflags +frag_keyframe+empty_moov
gen h264_trim.mp4 $(vid) -c:v libx264 -pix_fmt yuv420p -g 15 -bf 2 -vf "trim=start_frame=7,setpts=PTS-STARTPTS"
gen h264_offset.mp4 -itsoffset 1 $(vid) -c:v libx264 -pix_fmt yuv420p -g 15
gen h264_long_gop.mp4 $(vid) -c:v libx264 -pix_fmt yuv420p -g 200 -keyint_min 200 -sc_threshold 0
gen h264.mov $(vid) -c:v libx264 -pix_fmt yuv420p -g 15
gen h264_odd.mp4 -f lavfi -i "testsrc2=size=322x182:rate=15:duration=2" -c:v libx264 -pix_fmt yuv420p -g 10
gen hevc.mp4 $(vid) -c:v libx265 -pix_fmt yuv420p -x265-params "keyint=15:log-level=error" -tag:v hvc1
gen hevc.mkv $(vid) -c:v libx265 -pix_fmt yuv420p -x265-params "keyint=15:log-level=error"
gen vp9.mp4 $(vid) -c:v libvpx-vp9 -g 15 -b:v 300k
gen av1.mp4 $(vid) -c:v libsvtav1 -g 15 -pix_fmt yuv420p
gen mpeg4.mp4 $(vid) -c:v mpeg4 -g 15
gen mjpeg.mov $(vid) -c:v mjpeg -q:v 3
gen h264.mkv $(vid) -c:v libx264 -pix_fmt yuv420p -g 15
gen h264_audio.mkv $(vid) $(aud) -c:v libx264 -pix_fmt yuv420p -g 15 -c:a libopus -shortest
gen h264_live.mkv $(vid) -c:v libx264 -pix_fmt yuv420p -g 15 -f matroska -live 1
gen h264_bframes.mkv $(vid) -c:v libx264 -pix_fmt yuv420p -g 15 -bf 4
gen vp8.mkv $(vid) ${=vp8}
gen vp9.mkv $(vid) -c:v libvpx-vp9 -g 15 -b:v 300k
gen av1.mkv $(vid) -c:v libsvtav1 -g 15 -pix_fmt yuv420p
gen mjpeg.mkv $(vid) -c:v mjpeg -q:v 3
gen vp8.webm $(vid) ${=vp8}
gen vp8_audio.webm $(vid) $(aud) ${=vp8} -c:a libopus -shortest
gen vp8_live.webm $(vid) ${=vp8} -f webm -live 1
gen vp9.webm $(vid) -c:v libvpx-vp9 -g 15 -b:v 300k
gen av1.webm $(vid) -c:v libsvtav1 -g 15 -pix_fmt yuv420p
gen vp8_odd.webm -f lavfi -i "testsrc2=size=321x179:rate=15:duration=2" ${=vp8}
gen mjpeg.avi $(vid) -c:v mjpeg -q:v 3
gen mjpeg_stdhuff.avi $(vid) -c:v mjpeg -q:v 3 -huffman default
gen mjpeg_audio.avi $(vid) $(aud) -c:v mjpeg -q:v 3 -c:a pcm_s16le -shortest
gen mjpeg_odd.avi -f lavfi -i "testsrc2=size=321x179:rate=15:duration=2" -c:v mjpeg -q:v 3 -pix_fmt yuvj422p
gen h264.avi $(vid) -c:v libx264 -pix_fmt yuv420p -g 15
gen mpeg4.avi $(vid) -c:v mpeg4 -g 15
gen h264.ts $(vid) -c:v libx264 -pix_fmt yuv420p -g 15
gen h264_audio.ts $(vid) $(aud) -c:v libx264 -pix_fmt yuv420p -g 15 -c:a aac -shortest
gen h264_bframes.ts $(vid) -c:v libx264 -pix_fmt yuv420p -g 15 -bf 4
gen hevc.ts $(vid) -c:v libx265 -pix_fmt yuv420p -x265-params "keyint=15:log-level=error"
gen mpeg2.ts $(vid) -c:v mpeg2video -g 15
gen mpeg2.mpg $(vid) -c:v mpeg2video -g 15 -f mpegts

for f in vp8.mkv vp8.webm vp8_audio.webm vp8_odd.webm vp8_live.webm; do ref "$f" yuv420p; done
for f in mjpeg.mov mjpeg.mkv mjpeg.avi mjpeg_audio.avi; do
  ref "$f" yuvj420p
  ffmpeg -v error -y -i "$f" -an -f rawvideo -pix_fmt rgb24 "$f.rgb"
done
ref mjpeg_odd.avi yuvj422p
ffmpeg -v error -y -i mjpeg_odd.avi -an -f rawvideo -pix_fmt rgb24 mjpeg_odd.avi.rgb
