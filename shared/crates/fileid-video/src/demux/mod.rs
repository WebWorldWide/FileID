//! Container detection and per-container sample indexing.

pub mod avi;
pub mod isobmff;
pub mod matroska;
pub mod mpegts;

use std::io::{Read, Seek};

use crate::io::BoundedReader;
use crate::{Container, Error, Index, Result, SampleRef};

#[derive(Clone, Copy, Debug)]
pub enum Stop {
    Never,
    Headers,
    AtFraction(f64),
}

impl Stop {
    pub fn resolve(self, duration_ns: Option<u64>) -> Option<i64> {
        match (self, duration_ns) {
            (Self::Headers, Some(_)) => Some(0),
            (Self::AtFraction(f), Some(d)) => Some((d as f64 * f.clamp(0.0, 1.0)) as i64),
            _ => None,
        }
    }
}

pub fn sniff(head: &[u8]) -> Option<Container> {
    if head.starts_with(&[0x1A, 0x45, 0xDF, 0xA3]) {
        return Some(Container::Matroska);
    }
    if head.len() >= 12 && &head[..4] == b"RIFF" && &head[8..12] == b"AVI " {
        return Some(Container::Avi);
    }
    let kind = head.get(4..8)?;
    matches!(
        kind,
        b"ftyp" | b"moov" | b"mdat" | b"wide" | b"free" | b"skip"
    )
    .then_some(Container::IsoBmff)
}

pub fn index<R: Read + Seek>(r: &mut BoundedReader<R>, stop: Stop) -> Result<Index> {
    let mut head = [0u8; 16];
    let n = r.len().min(16) as usize;
    r.read_exact_at(0, &mut head[..n])?;
    let container = match sniff(&head[..n]) {
        Some(c) => c,
        None if looks_like_transport_stream(r) => Container::MpegTs,
        None => return Err(Error::UnknownContainer),
    };
    let mut index = match container {
        Container::IsoBmff => isobmff::parse(r, stop),
        Container::Matroska | Container::WebM => matroska::parse(r, stop),
        Container::Avi => avi::parse(r, stop),
        Container::MpegTs => mpegts::parse(r, stop),
    }?;
    if index.track.duration_ns.is_none() {
        index.track.duration_ns = span_duration(&index.samples);
    }
    Ok(index)
}

fn span_duration(samples: &[SampleRef]) -> Option<u64> {
    let first = i128::from(samples.iter().map(|s| s.pts_ns).min()?);
    let last = i128::from(samples.iter().map(|s| s.pts_ns).max()?);
    let gaps = i128::try_from(samples.len().checked_sub(1).filter(|g| *g > 0)?).ok()?;
    u64::try_from((last - first) + (last - first) / gaps)
        .ok()
        .filter(|d| *d > 0)
}

/// Tracks whether a key frame at or after the stop time has been indexed, looking at each sample once.
pub(crate) struct Reach {
    stop_ns: Option<i64>,
    checked: usize,
    done: bool,
}

impl Reach {
    pub(crate) fn new(stop_ns: Option<i64>) -> Self {
        Self {
            stop_ns,
            checked: 0,
            done: false,
        }
    }

    pub(crate) fn reached(&mut self, samples: &[SampleRef]) -> bool {
        let Some(stop) = self.stop_ns else {
            return false;
        };
        let fresh = samples.get(self.checked..).unwrap_or_default();
        self.done |= fresh.iter().any(|s| s.is_key && s.pts_ns >= stop);
        self.checked = samples.len();
        self.done
    }
}

fn looks_like_transport_stream<R: Read + Seek>(r: &mut BoundedReader<R>) -> bool {
    mpegts::probe_framing(r)
}

pub fn read_sample<R: Read + Seek>(
    r: &mut BoundedReader<R>,
    index: &Index,
    sample: &SampleRef,
) -> Result<Vec<u8>> {
    if index.container == Container::MpegTs {
        return mpegts::read_sample(r, index.track.track_id as u16, sample);
    }
    if u64::from(sample.size) > crate::limits::MAX_SAMPLE_BYTES {
        return Err(Error::LimitExceeded("sample size"));
    }
    r.read_vec_at(sample.offset, u64::from(sample.size))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(pts_ns: i64) -> SampleRef {
        SampleRef {
            offset: 0,
            size: 1,
            pts_ns,
            is_key: true,
        }
    }

    #[test]
    fn span_duration_adds_one_average_gap() {
        assert_eq!(span_duration(&[at(0), at(10), at(20)]), Some(30));
        assert_eq!(span_duration(&[at(5)]), None);
    }

    #[test]
    fn span_duration_survives_extreme_timestamps_regression() {
        assert_eq!(span_duration(&[at(i64::MIN), at(i64::MAX)]), None);
    }
}
