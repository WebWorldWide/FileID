Generated clips for the own-video tests: ffmpeg `testsrc2` at 320x180, 10 fps, 2 s, a key frame every 5 frames. They contain no third-party material.

- `h264.mkv`, `h264.avi`: libx264, no B-frames.
- `hevc.mkv`: libx265, `hvc1` tag.
- `vp8.webm`: libvpx.
- `mjpeg.avi`: ffmpeg `mjpeg`, `-q:v 20`.
- `dated.avi`: ffmpeg `mjpeg` 64x48, with an `ICRD` date of 2008-03-10.
