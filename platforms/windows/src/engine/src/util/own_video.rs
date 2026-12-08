//! Preview frames cut out of a video container by `fileid-video`, with no child process: Motion-JPEG, VP8 and VP9 key frames decode
//! in process, and H.264 or HEVC samples are handed to the platform decoder by the caller.

use std::fs::File;
use std::path::Path;

use crate::util::error::{format_err, Context, Result};
use fileid_video::KeyframeSample;

use super::path_safety::to_extended_length;

const QUARTER: f64 = 0.25;

pub(crate) struct Frame {
    pub(crate) width: u32,
    pub(crate) height: u32,
    pub(crate) rgb: Vec<u8>,
}

/// The key frame at or before a quarter of the way into the video, whatever its codec.
pub(crate) fn quarter_sample(path: &Path) -> Result<KeyframeSample> {
    let file = File::open(to_extended_length(path)).context("The video could not be opened")?;
    fileid_video::keyframe_near(file, QUARTER).map_err(|error| format_err!("{error}"))
}

/// Decodes a sample whose codec has an in-process decoder (Motion-JPEG, VP8, VP9); the frame fits within 1280 pixels.
pub(crate) fn decode(sample: &KeyframeSample) -> Result<Frame> {
    let frame = fileid_video::decode_keyframe(sample).map_err(|error| format_err!("{error}"))?;
    Ok(Frame { width: frame.width, height: frame.height, rgb: frame.rgb })
}

#[cfg(not(all(target_os = "macos", feature = "apple-adapters")))]
/// The preview frame of a Motion-JPEG, VP8 or VP9 video, or an error when it holds another codec or is damaged.
pub(crate) fn frame_in_process(path: &Path) -> Result<Frame> {
    let file = File::open(to_extended_length(path)).context("The video could not be opened")?;
    let probe = fileid_video::probe(file).map_err(|error| format_err!("{error}"))?;
    if !matches!(probe.track.codec, fileid_video::Codec::Mjpeg | fileid_video::Codec::Vp8 | fileid_video::Codec::Vp9) {
        crate::util::error::bail!("No in-process decoder for {:?}", probe.track.codec);
    }
    decode(&quarter_sample(path)?)
}

#[cfg(any(target_os = "linux", test))]
/// The duration of a video in seconds from its container header, for containers `fileid-video` reads.
pub(crate) fn duration_seconds(path: &Path) -> Option<f64> {
    let file = File::open(to_extended_length(path)).ok()?;
    let nanoseconds = fileid_video::probe(file).ok()?.track.duration_ns?;
    Some(nanoseconds as f64 / 1e9).filter(|seconds| *seconds > 0.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn clip(name: &str) -> std::path::PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/own-video-media").join(name)
    }

    #[test]
    fn motion_jpeg_vp8_and_vp9_clips_decode_to_a_non_flat_frame_without_a_child_process() {
        for name in ["mjpeg.avi", "vp8.webm", "vp9.webm"] {
            let frame = decode(&quarter_sample(&clip(name)).unwrap()).unwrap_or_else(|error| panic!("{name}: {error:#}"));
            assert_eq!((frame.width, frame.height), (320, 180), "{name}");
            assert_eq!(frame.rgb.len(), 320 * 180 * 3);
            assert!(frame.rgb.iter().any(|byte| *byte != frame.rgb[0]), "{name}: flat frame");
        }
    }

    #[cfg(not(all(target_os = "macos", feature = "apple-adapters")))]
    #[test]
    fn only_motion_jpeg_vp8_and_vp9_have_an_in_process_frame() {
        assert!(frame_in_process(&clip("mjpeg.avi")).is_ok());
        assert!(frame_in_process(&clip("vp8.webm")).is_ok());
        assert!(frame_in_process(&clip("vp9.webm")).is_ok());
        let error = frame_in_process(&clip("h264.mkv")).err().expect("H.264 has no in-process decoder");
        assert!(format!("{error:#}").contains("No in-process decoder"), "{error:#}");
        assert!(frame_in_process(Path::new("/nonexistent/clip.mkv")).is_err());
    }

    #[test]
    fn the_duration_comes_from_the_container_header() {
        for name in ["h264.mkv", "h264.avi", "hevc.mkv", "mjpeg.avi", "vp8.webm", "vp9.webm"] {
            let seconds = duration_seconds(&clip(name)).unwrap_or_else(|| panic!("{name}: no duration"));
            assert!((seconds - 2.0).abs() < 0.2, "{name}: {seconds}");
        }
        assert_eq!(duration_seconds(Path::new("/nonexistent/clip.mkv")), None);
    }
}
