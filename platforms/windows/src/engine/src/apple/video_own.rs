//! Preview frames for videos AVFoundation cannot open (mkv, avi, webm): `fileid-video` finds and cuts the key frame,
//! Motion-JPEG, VP8 and VP9 key frames decode in process, and H.264 and HEVC go to VideoToolbox through FileIDAppleKit.

use super::ffi;
use crate::util::own_video::{self, Frame};
use crate::util::error::{bail, ensure, format_err, Context, Result};
use fileid_video::{Codec, KeyframeSample, nal};
use std::path::Path;

const MAX_EDGE: u32 = 1280;

pub(crate) fn keyframe_25pct(path: &Path) -> Result<Frame> {
    let sample = own_video::quarter_sample(path)?;
    match sample.track.codec {
        Codec::H264 | Codec::Hevc => decode_with_videotoolbox(&sample),
        Codec::Mjpeg | Codec::Vp8 | Codec::Vp9 => own_video::decode(&sample),
        codec => bail!("No in-process decoder for {codec:?}"),
    }
}

fn decode_with_videotoolbox(sample: &KeyframeSample) -> Result<Frame> {
    let input = nal::decoder_input(sample).map_err(|error| format_err!("{error}"))?;
    let mut sets = Vec::new();
    for set in &input.parameter_sets {
        sets.extend(u16::try_from(set.len()).context("parameter set too large")?.to_be_bytes());
        sets.extend(set);
    }
    let (mut width, mut height) = (0u32, 0u32);
    let length = u32::try_from(input.nal_length_size).context("NAL length size")?;
    // SAFETY: both buffers outlive the call and the out-pointers are valid for one u32 each.
    let pixels = unsafe {
        ffi::fileid_apple_decode_sample(input.hevc, length, sets.as_ptr(), sets.len(), input.sample.as_ptr(), input.sample.len(), MAX_EDGE, &raw mut width, &raw mut height)
    };
    ensure!(!pixels.is_null(), "VideoToolbox could not decode the key frame");
    let size = (width as usize).checked_mul(height as usize).and_then(|n| n.checked_mul(3));
    // SAFETY: the adapter returned `size` bytes it allocated for us.
    let rgb = size.map(|size| unsafe { std::slice::from_raw_parts(pixels, size) }.to_vec());
    // SAFETY: released exactly once, with the adapter's allocator.
    unsafe { ffi::fileid_apple_free(pixels.cast()) };
    let rgb = rgb.context("The decoded frame size overflows")?;
    ensure!(width > 0 && height > 0, "VideoToolbox returned an empty frame");
    Ok(Frame { width, height, rgb })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn clip(name: &str) -> std::path::PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/own-video-media").join(name)
    }

    #[test]
    fn h264_and_hevc_key_frames_in_mkv_and_avi_decode_through_videotoolbox() {
        for name in ["h264.mkv", "h264.avi", "hevc.mkv"] {
            let frame = keyframe_25pct(&clip(name)).unwrap_or_else(|error| panic!("{name}: {error:#}"));
            assert_eq!((frame.width, frame.height), (320, 180), "{name}");
            assert_eq!(frame.rgb.len(), 320 * 180 * 3);
            assert!(frame.rgb.iter().any(|byte| *byte != frame.rgb[0]), "{name}: flat frame");
        }
    }

    #[test]
    fn a_file_that_is_not_a_video_container_is_an_error() {
        let path = std::env::temp_dir().join(format!("fileid-own-video-{}.mkv", std::process::id()));
        std::fs::write(&path, vec![0x1A; 4096]).unwrap();
        assert!(keyframe_25pct(&path).is_err());
        let _ = std::fs::remove_file(&path);
    }
}
