//! Sample tables from `stbl` expanded into per-sample offsets, sizes and times.

use crate::bytes::Cursor;
use crate::limits::{MAX_TABLE_ENTRIES, check_table};
use crate::{Error, Result};

pub struct SampleTable {
    pub sizes: Vec<u32>,
    pub offsets: Vec<u64>,
    pub dts: Vec<i64>,
    pub cts_offsets: Vec<i64>,
    pub is_sync: Vec<bool>,
}

pub struct StblBoxes<'a> {
    pub stsz: &'a [u8],
    pub stsc: &'a [u8],
    pub chunk_offsets: &'a [u8],
    pub chunk_offsets_64: bool,
    pub stts: &'a [u8],
    pub ctts: Option<&'a [u8]>,
    pub stss: Option<&'a [u8]>,
}

fn table_header<'a>(payload: &'a [u8], entry_bytes: usize) -> Result<(Cursor<'a>, usize, u8)> {
    let mut c = Cursor::new(payload);
    let version = c.u8()?;
    c.skip(3)?;
    let count = check_table(u64::from(c.u32()?))?;
    let needed = count.checked_mul(entry_bytes).ok_or(Error::Truncated)?;
    if c.remaining() < needed {
        return Err(Error::Truncated);
    }
    Ok((c, count, version))
}

fn sizes(payload: &[u8]) -> Result<Vec<u32>> {
    let mut c = Cursor::new(payload);
    c.skip(4)?;
    let fixed = c.u32()?;
    let count = check_table(u64::from(c.u32()?))?;
    if fixed != 0 {
        return Ok(vec![fixed; count]);
    }
    if c.remaining() / 4 < count {
        return Err(Error::Truncated);
    }
    (0..count).map(|_| c.u32()).collect()
}

fn runs(payload: &[u8]) -> Result<Vec<(u32, u32)>> {
    let (mut c, count, _) = table_header(payload, 8)?;
    (0..count).map(|_| Ok((c.u32()?, c.u32()?))).collect()
}

fn expand_runs(runs: &[(u32, u32)], total: usize) -> Result<Vec<i64>> {
    let mut out = Vec::with_capacity(total);
    for &(count, value) in runs {
        for _ in 0..count {
            if out.len() >= total {
                return Ok(out);
            }
            out.push(i64::from(value));
        }
    }
    Ok(out)
}

fn chunk_offsets(payload: &[u8], wide: bool) -> Result<Vec<u64>> {
    let (mut c, count, _) = table_header(payload, if wide { 8 } else { 4 })?;
    (0..count)
        .map(|_| {
            if wide {
                c.u64()
            } else {
                c.u32().map(u64::from)
            }
        })
        .collect()
}

fn samples_per_chunk(payload: &[u8]) -> Result<Vec<(u32, u32)>> {
    let (mut c, count, _) = table_header(payload, 12)?;
    (0..count)
        .map(|_| {
            let first = c.u32()?;
            let per = c.u32()?;
            c.skip(4)?;
            Ok((first, per))
        })
        .collect()
}

fn locate(sizes: &[u32], offsets: &[u64], stsc: &[(u32, u32)]) -> Result<Vec<u64>> {
    let mut out = Vec::with_capacity(sizes.len());
    let mut next = 0usize;
    for (chunk_idx, &base) in offsets.iter().enumerate() {
        let chunk_no = chunk_idx as u64 + 1;
        let run = stsc
            .iter()
            .rev()
            .find(|(first, _)| u64::from(*first) <= chunk_no);
        let per = run.map_or(0, |r| r.1) as usize;
        let mut pos = base;
        for _ in 0..per {
            let Some(&size) = sizes.get(next) else {
                return Ok(out);
            };
            out.push(pos);
            pos = pos
                .checked_add(u64::from(size))
                .ok_or(Error::Malformed("chunk offset overflow"))?;
            next += 1;
        }
    }
    Ok(out)
}

fn composition_offsets(payload: Option<&[u8]>, total: usize) -> Result<Vec<i64>> {
    let Some(payload) = payload else {
        return Ok(vec![0; total]);
    };
    let (mut c, count, version) = table_header(payload, 8)?;
    let mut out = Vec::with_capacity(total);
    for _ in 0..count {
        let n = c.u32()?;
        let raw = c.u32()?;
        let offset = if version == 0 {
            i64::from(raw)
        } else {
            i64::from(raw as i32)
        };
        for _ in 0..n {
            if out.len() >= total {
                return Ok(out);
            }
            out.push(offset);
        }
    }
    out.resize(total, 0);
    Ok(out)
}

fn sync_flags(payload: Option<&[u8]>, total: usize) -> Result<Vec<bool>> {
    let Some(payload) = payload else {
        return Ok(vec![true; total]);
    };
    let (mut c, count, _) = table_header(payload, 4)?;
    let mut flags = vec![false; total];
    for _ in 0..count {
        let number = c.u32()? as usize;
        if let Some(slot) = number.checked_sub(1).and_then(|i| flags.get_mut(i)) {
            *slot = true;
        }
    }
    Ok(flags)
}

pub fn build(boxes: &StblBoxes<'_>) -> Result<SampleTable> {
    let sizes = sizes(boxes.stsz)?;
    let offsets = chunk_offsets(boxes.chunk_offsets, boxes.chunk_offsets_64)?;
    let stsc = samples_per_chunk(boxes.stsc)?;
    let located = locate(&sizes, &offsets, &stsc)?;
    let total = located.len().min(sizes.len());
    if total as u64 > MAX_TABLE_ENTRIES {
        return Err(Error::LimitExceeded("sample count"));
    }
    let deltas = expand_runs(&runs(boxes.stts)?, total)?;
    let total = total.min(deltas.len());
    let mut dts = Vec::with_capacity(total);
    let mut clock = 0i64;
    for delta in &deltas[..total] {
        dts.push(clock);
        clock = clock.saturating_add(*delta);
    }
    let mut sizes = sizes;
    sizes.truncate(total);
    let mut offsets = located;
    offsets.truncate(total);
    Ok(SampleTable {
        sizes,
        offsets,
        dts,
        cts_offsets: composition_offsets(boxes.ctts, total)?,
        is_sync: sync_flags(boxes.stss, total)?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn full(entries: &[u32], count: u32) -> Vec<u8> {
        let mut v = vec![0, 0, 0, 0];
        v.extend(count.to_be_bytes());
        v.extend(entries.iter().flat_map(|e| e.to_be_bytes()));
        v
    }

    #[test]
    fn locates_samples_across_chunks() {
        let sizes = [10, 20, 30];
        let located = locate(&sizes, &[100, 500], &[(1, 2), (2, 1)]).unwrap();
        assert_eq!(located, vec![100, 110, 500]);
    }

    #[test]
    fn huge_declared_counts_fail_before_allocating() {
        let mut bogus = vec![0, 0, 0, 0];
        bogus.extend(u32::MAX.to_be_bytes());
        assert!(matches!(runs(&bogus), Err(Error::LimitExceeded(_))));
        let short = full(&[1, 2], 1000);
        assert!(matches!(runs(&short), Err(Error::Truncated)));
    }

    #[test]
    fn run_expansion_never_exceeds_sample_total() {
        let out = expand_runs(&[(u32::MAX, 5)], 3).unwrap();
        assert_eq!(out, vec![5, 5, 5]);
    }

    #[test]
    fn signed_composition_offsets_need_version_one() {
        let mut v1 = full(&[1, (-2i32) as u32], 1);
        v1[0] = 1;
        assert_eq!(composition_offsets(Some(&v1), 1).unwrap(), vec![-2]);
        let v0 = full(&[1, (-2i32) as u32], 1);
        assert_eq!(
            composition_offsets(Some(&v0), 1).unwrap(),
            vec![i64::from(u32::MAX - 1)]
        );
    }

    #[test]
    fn sync_numbers_are_one_based_and_bounds_checked() {
        let stss = full(&[1, 3, 99], 3);
        assert_eq!(sync_flags(Some(&stss), 3).unwrap(), vec![true, false, true]);
    }
}
