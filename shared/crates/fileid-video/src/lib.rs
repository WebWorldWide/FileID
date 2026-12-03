//! In-process video probing and key-frame extraction with no dependencies.

pub mod audio;
pub mod bits;
pub mod bytes;
pub mod codec;
pub mod dates;
pub mod demux;
pub mod dims;
mod error;
pub mod frame;
pub mod io;
pub mod limits;
pub mod mux;
pub mod nal;
pub mod seek;
pub mod types;
pub mod walk;

use std::io::{Read, Seek};

pub use error::{Error, Result};
pub use types::*;

use demux::Stop;
use io::BoundedReader;

pub struct Probe {
    pub container: Container,
    pub track: VideoTrack,
}

pub fn probe<R: Read + Seek>(source: R) -> Result<Probe> {
    let mut reader = BoundedReader::new(source)?;
    let index = demux::index(&mut reader, Stop::AtFraction(0.0))?;
    Ok(Probe {
        container: index.container,
        track: index.track,
    })
}

pub fn keyframe_near<R: Read + Seek>(source: R, fraction: f64) -> Result<KeyframeSample> {
    let mut reader = BoundedReader::new(source)?;
    let index = demux::index(&mut reader, Stop::AtFraction(fraction))?;
    let target = index
        .track
        .duration_ns
        .map_or(0, |d| (d as f64 * fraction.clamp(0.0, 1.0)) as i64);
    let chosen = seek::pick_keyframe(&index.samples, target)
        .ok_or(Error::Malformed("video track has no samples"))?;
    let sample = index.samples[chosen];
    let data = demux::read_sample(&mut reader, &index, &sample)?;
    Ok(KeyframeSample {
        container: index.container,
        track: index.track,
        sample,
        data,
    })
}

pub fn decode_keyframe(sample: &KeyframeSample) -> Result<Frame> {
    codec::decode_keyframe(sample)
}
