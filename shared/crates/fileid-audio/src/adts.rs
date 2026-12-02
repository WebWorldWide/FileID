use std::io::{Read, Seek};

use crate::input::Input;
use crate::{Bad, Res, Tag};

/// `at` is the offset of the `FF F1` marker.
pub(crate) fn read<R: Read + Seek>(inp: &mut Input<R>, at: u64) -> Res<Vec<Tag>> {
    let mut b = [0u8; 7];
    inp.fill(at, &mut b).ok_or(Bad)?;
    let sample_rate_index = (b[2] >> 2) & 0xf;
    if sample_rate_index >= 13 {
        return Err(Bad);
    }
    let frame_len = (usize::from(b[3] & 0x3) << 11) | (usize::from(b[4]) << 3) | usize::from(b[5] >> 5);
    if frame_len < 7 || b[6] & 0x3 != 0 {
        return Err(Bad);
    }
    let total = inp.len().wrapping_sub(at);
    if total.wrapping_sub(at) / 4 == 0 {
        return Err(Bad);
    }
    Ok(Vec::new())
}
