//! In-process key-frame decoders for royalty-free codecs.

pub mod mjpeg;
pub mod vp8;
pub mod vp9;

use crate::frame::into_frame;
use crate::{Codec, Error, Frame, KeyframeSample, Result};

pub fn decode_keyframe(sample: &KeyframeSample) -> Result<Frame> {
    match sample.track.codec {
        Codec::Mjpeg => into_frame(&mjpeg::decode_planes(&sample.data)?),
        Codec::Vp8 => into_frame(&vp8::decode_planes(&sample.data)?),
        Codec::Vp9 => into_frame(&vp9::decode_planes(&sample.data)?),
        codec => Err(Error::Unsupported { codec }),
    }
}
