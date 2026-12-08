Generated clips for the own-video tests: ffmpeg `testsrc2` at 320x180, 10 fps, 2 s, a key frame every 5 frames. They contain no third-party material.

- `h264.mkv`, `h264.avi`: libx264, no B-frames.
- `hevc.mkv`: libx265, `hvc1` tag.
- `vp8.webm`: libvpx.
- `mjpeg.avi`: ffmpeg `mjpeg`, `-q:v 20`.
- `dated.avi`: ffmpeg `mjpeg` 64x48, with an `ICRD` date of 2008-03-10.
- `vp9.webm`: libvpx-vp9 `-g 5 -crf 33`.
- `mpeg4-cover.mkv`: ffmpeg `mpeg4` 64x36 with a 48x32 JPEG cover attached; no in-process decoder takes MPEG-4 part 2, so the preview is the cover.
