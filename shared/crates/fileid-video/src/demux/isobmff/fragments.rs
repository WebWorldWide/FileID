//! Fragmented MP4 as a copy source: the sample list of every track from the `moof` boxes, with no payload read.

use std::io::{Read, Seek, SeekFrom};
use std::sync::atomic::{AtomicBool, Ordering};

use super::boxes::{Walker, find, parse_header};
use crate::bytes::Cursor;
use crate::limits::MAX_METADATA_BYTES;
use crate::{Error, Result};

const BASE_DATA_OFFSET: u32 = 0x1;
const SAMPLE_DESCRIPTION_INDEX: u32 = 0x2;
const DEFAULT_DURATION: u32 = 0x8;
const DEFAULT_SIZE: u32 = 0x10;
const DEFAULT_FLAGS: u32 = 0x20;
const DEFAULT_BASE_IS_MOOF: u32 = 0x2_0000;
const TRUN_DATA_OFFSET: u32 = 0x1;
const TRUN_FIRST_FLAGS: u32 = 0x4;
const TRUN_DURATION: u32 = 0x100;
const TRUN_SIZE: u32 = 0x200;
const TRUN_FLAGS: u32 = 0x400;
const TRUN_CTS: u32 = 0x800;
const NON_SYNC: u32 = 0x1_0000;
const DEPENDS_ON_OTHERS: u32 = 0x0100_0000;

const MAX_SAMPLES: usize = 30_000_000;
// A sample table costs 40 bytes a sample however small the sample is, so the count is tied to the file's size.
const MIN_AVERAGE_SAMPLE_BYTES: u64 = 4;
const MAX_TRACKS: usize = 64;
const MAX_MOOF_BYTES: u64 = 64 << 20;
const MAX_MOOV_BYTES: u64 = 256 << 20;
const MAX_TOP_LEVEL_BOXES: usize = 4_000_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FragmentSample {
    pub track_id: u32,
    pub offset: u64,
    pub size: u32,
    pub dts: i64,
    pub cts_offset: i32,
    pub duration: u32,
    pub sync: bool,
}

#[derive(Debug)]
pub struct Fragmented {
    pub moov: Vec<u8>,
    pub samples: Vec<FragmentSample>,
}

#[derive(Clone, Copy, Default)]
struct Defaults {
    duration: u32,
    size: u32,
    flags: u32,
}

struct Clock {
    track_id: u32,
    next_dts: i64,
    last: Option<usize>,
}

struct State {
    defaults: Vec<(u32, Defaults)>,
    clocks: Vec<Clock>,
    samples: Vec<FragmentSample>,
}

fn trex_defaults(moov: &[u8], walker: &mut Walker) -> Result<Vec<(u32, Defaults)>> {
    let top = walker.children(moov, 1)?;
    let Some(mvex) = find(&top, b"mvex") else {
        return Ok(Vec::new());
    };
    let mut out = Vec::new();
    for trex in walker
        .children(mvex, 2)?
        .iter()
        .filter(|b| &b.kind == b"trex")
    {
        let mut c = Cursor::new(trex.payload);
        c.skip(4)?;
        let track_id = c.u32()?;
        c.skip(4)?;
        out.push((
            track_id,
            Defaults {
                duration: c.u32()?,
                size: c.u32()?,
                flags: c.u32()?,
            },
        ));
    }
    Ok(out)
}

impl State {
    fn clock(&mut self, track_id: u32) -> Result<usize> {
        if let Some(i) = self.clocks.iter().position(|c| c.track_id == track_id) {
            return Ok(i);
        }
        if self.clocks.len() >= MAX_TRACKS {
            return Err(Error::LimitExceeded("fragment track count"));
        }
        self.clocks.push(Clock {
            track_id,
            next_dts: 0,
            last: None,
        });
        Ok(self.clocks.len() - 1)
    }

    fn moof(
        &mut self,
        moof: &[u8],
        moof_offset: u64,
        file_len: u64,
        walker: &mut Walker,
    ) -> Result<()> {
        let mut previous_end = moof_offset;
        for traf in walker
            .children(moof, 1)?
            .iter()
            .filter(|b| &b.kind == b"traf")
        {
            previous_end = self.traf(traf.payload, moof_offset, previous_end, file_len, walker)?;
        }
        Ok(())
    }

    fn traf(
        &mut self,
        traf: &[u8],
        moof_offset: u64,
        previous_end: u64,
        file_len: u64,
        walker: &mut Walker,
    ) -> Result<u64> {
        let children = walker.children(traf, 2)?;
        let tfhd = find(&children, b"tfhd").ok_or(Error::Malformed("fragment without tfhd"))?;
        let mut c = Cursor::new(tfhd);
        let flags = c.u32()? & 0x00FF_FFFF;
        let track_id = c.u32()?;
        let base = if flags & BASE_DATA_OFFSET != 0 {
            c.u64()?
        } else if flags & DEFAULT_BASE_IS_MOOF != 0 {
            moof_offset
        } else {
            previous_end
        };
        if flags & SAMPLE_DESCRIPTION_INDEX != 0 && c.u32()? > 1 {
            return Err(Error::Refused("several sample descriptions in one track"));
        }
        let trex = self
            .defaults
            .iter()
            .find(|(id, _)| *id == track_id)
            .map_or_else(Defaults::default, |(_, d)| *d);
        let defaults = Defaults {
            duration: if flags & DEFAULT_DURATION != 0 {
                c.u32()?
            } else {
                trex.duration
            },
            size: if flags & DEFAULT_SIZE != 0 {
                c.u32()?
            } else {
                trex.size
            },
            flags: if flags & DEFAULT_FLAGS != 0 {
                c.u32()?
            } else {
                trex.flags
            },
        };
        let clock = self.clock(track_id)?;
        if let Some(tfdt) = find(&children, b"tfdt") {
            let mut t = Cursor::new(tfdt);
            let version = t.u8()?;
            t.skip(3)?;
            let start = if version == 1 {
                i64::try_from(t.u64()?).map_err(|_| Error::Malformed("fragment decode time"))?
            } else {
                i64::from(t.u32()?)
            };
            self.bridge_gap(clock, start);
        }
        let mut end = base;
        for trun in children.iter().filter(|b| &b.kind == b"trun") {
            end = self.trun(trun.payload, track_id, clock, base, end, defaults, file_len)?;
        }
        Ok(end)
    }

    fn bridge_gap(&mut self, clock: usize, start: i64) {
        let slot = &mut self.clocks[clock];
        if let Some(last) = slot.last
            && start > slot.next_dts
            && let Ok(gap) = u32::try_from(start - slot.next_dts)
            && let Some(longer) = self.samples[last].duration.checked_add(gap)
        {
            self.samples[last].duration = longer;
        }
        slot.next_dts = start;
    }

    #[allow(clippy::too_many_arguments)]
    fn trun(
        &mut self,
        payload: &[u8],
        track_id: u32,
        clock: usize,
        base: u64,
        previous_end: u64,
        defaults: Defaults,
        file_len: u64,
    ) -> Result<u64> {
        let mut c = Cursor::new(payload);
        let word = c.u32()?;
        let version = (word >> 24) as u8;
        let flags = word & 0x00FF_FFFF;
        let count = c.u32()? as usize;
        let mut position = if flags & TRUN_DATA_OFFSET != 0 {
            base.checked_add_signed(i64::from(c.i32()?))
                .ok_or(Error::Malformed("fragment data offset"))?
        } else {
            previous_end
        };
        let first_flags = if flags & TRUN_FIRST_FLAGS != 0 {
            Some(c.u32()?)
        } else {
            None
        };
        let per_sample = [TRUN_DURATION, TRUN_SIZE, TRUN_FLAGS, TRUN_CTS]
            .iter()
            .filter(|bit| flags & **bit != 0)
            .count()
            * 4;
        if per_sample > 0 && count > c.remaining() / per_sample {
            return Err(Error::Truncated);
        }
        let total = self.samples.len().saturating_add(count);
        if total > MAX_SAMPLES || (total as u64).saturating_mul(MIN_AVERAGE_SAMPLE_BYTES) > file_len
        {
            return Err(Error::LimitExceeded("fragment sample count"));
        }
        for index in 0..count {
            let duration = if flags & TRUN_DURATION != 0 {
                c.u32()?
            } else {
                defaults.duration
            };
            let size = if flags & TRUN_SIZE != 0 {
                c.u32()?
            } else {
                defaults.size
            };
            let sample_flags = if flags & TRUN_FLAGS != 0 {
                c.u32()?
            } else {
                defaults.flags
            };
            let sample_flags = if index == 0 {
                first_flags.unwrap_or(sample_flags)
            } else {
                sample_flags
            };
            let cts = if flags & TRUN_CTS != 0 {
                let raw = c.u32()?;
                if version == 0 {
                    i32::try_from(raw).map_err(|_| Error::Malformed("composition offset"))?
                } else {
                    raw as i32
                }
            } else {
                0
            };
            if size == 0 {
                return Err(Error::Malformed("empty sample"));
            }
            let end = position
                .checked_add(u64::from(size))
                .filter(|end| *end <= file_len)
                .ok_or(Error::Truncated)?;
            let slot = &mut self.clocks[clock];
            slot.last = Some(self.samples.len());
            self.samples.push(FragmentSample {
                track_id,
                offset: position,
                size,
                dts: slot.next_dts,
                cts_offset: cts,
                duration,
                sync: sample_flags & (NON_SYNC | DEPENDS_ON_OTHERS) == 0,
            });
            slot.next_dts = slot.next_dts.saturating_add(i64::from(duration));
            position = end;
        }
        Ok(position)
    }
}

fn read_body<R: Read + Seek>(
    source: &mut R,
    at: u64,
    header_len: u64,
    end: u64,
    limit: u64,
) -> Result<Vec<u8>> {
    let size = end - at - header_len;
    if size > limit {
        return Err(Error::LimitExceeded("fragment box size"));
    }
    source.seek(SeekFrom::Start(at + header_len))?;
    let mut data = vec![0u8; size as usize];
    source.read_exact(&mut data)?;
    Ok(data)
}

/// Whether the file's top-level boxes include a movie fragment.
pub fn is_fragmented<R: Read + Seek>(mut source: R) -> Result<bool> {
    let len = source.seek(SeekFrom::End(0))?;
    let mut at = 0u64;
    let mut seen = 0usize;
    while at.checked_add(8).is_some_and(|e| e <= len) {
        seen += 1;
        if seen > MAX_TOP_LEVEL_BOXES {
            return Err(Error::LimitExceeded("box count"));
        }
        let (header, end) = top_level(&mut source, at, len)?;
        if matches!(&header.kind, b"moof" | b"mfra") {
            return Ok(true);
        }
        at = end;
    }
    Ok(false)
}

fn top_level<R: Read + Seek>(
    source: &mut R,
    at: u64,
    len: u64,
) -> Result<(super::boxes::BoxHeader, u64)> {
    let mut head = [0u8; 16];
    let have = (len - at).min(16) as usize;
    source.seek(SeekFrom::Start(at))?;
    source.read_exact(&mut head[..have])?;
    let header = parse_header(&head[..have])?;
    let end = header.size.map_or(Some(len), |size| at.checked_add(size));
    match end {
        Some(end) if end <= len => Ok((header, end)),
        _ => Err(Error::Truncated),
    }
}

/// Reads the movie header and every sample of every track from a fragmented file. Samples whose bytes lie outside the
/// file, empty samples and several sample descriptions per track are refused so a copy never silently drops data.
pub fn scan<R: Read + Seek>(mut source: R, cancel: &AtomicBool) -> Result<Fragmented> {
    let len = source.seek(SeekFrom::End(0))?;
    let mut state = State {
        defaults: Vec::new(),
        clocks: Vec::new(),
        samples: Vec::new(),
    };
    let mut moov: Option<Vec<u8>> = None;
    let mut at = 0u64;
    let mut seen = 0usize;
    while at.checked_add(8).is_some_and(|e| e <= len) {
        if cancel.load(Ordering::Relaxed) {
            return Err(Error::DeadlineExceeded);
        }
        seen += 1;
        if seen > MAX_TOP_LEVEL_BOXES {
            return Err(Error::LimitExceeded("box count"));
        }
        let (header, end) = top_level(&mut source, at, len)?;
        match &header.kind {
            b"moov" if moov.is_none() => {
                let body = read_body(
                    &mut source,
                    at,
                    header.header_len,
                    end,
                    MAX_MOOV_BYTES.min(MAX_METADATA_BYTES * 8),
                )?;
                state.defaults = trex_defaults(&body, &mut Walker::default())?;
                moov = Some(body);
            }
            b"moof" => {
                if moov.is_none() {
                    return Err(Error::Malformed("fragment before the movie header"));
                }
                let body = read_body(&mut source, at, header.header_len, end, MAX_MOOF_BYTES)?;
                state.moof(&body, at, len, &mut Walker::default())?;
            }
            _ => {}
        }
        at = end;
    }
    let moov = moov.ok_or(Error::Malformed("no movie header"))?;
    if state.samples.is_empty() {
        return Err(Error::Malformed("no fragments"));
    }
    Ok(Fragmented {
        moov,
        samples: state.samples,
    })
}
