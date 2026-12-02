//! Header-level element walkers over a seekable reader, for metadata that sits outside the sample index.

use std::io::{Read, Seek, SeekFrom};

/// The EBML element starting at `at` inside a region ending at `limit`: its ID, where its payload starts and
/// where it ends. An unknown size (all value bits set) runs to the end of the region.
pub fn ebml_element_at<R: Read + Seek>(
    reader: &mut R,
    at: u64,
    limit: u64,
) -> Option<(u32, u64, u64)> {
    reader.seek(SeekFrom::Start(at)).ok()?;
    let mut first = [0u8; 1];
    reader.read_exact(&mut first).ok()?;
    let id_len = first[0].leading_zeros() as usize + 1;
    if id_len > 4 {
        return None;
    }
    let mut id = u32::from(first[0]);
    for _ in 1..id_len {
        let mut byte = [0u8; 1];
        reader.read_exact(&mut byte).ok()?;
        id = (id << 8) | u32::from(byte[0]);
    }
    reader.read_exact(&mut first).ok()?;
    let size_len = first[0].leading_zeros() as usize + 1;
    if size_len > 8 {
        return None;
    }
    let mut size = u64::from(first[0]) & (0xFF >> size_len);
    let mut unknown = size == (0xFF >> size_len);
    for _ in 1..size_len {
        let mut byte = [0u8; 1];
        reader.read_exact(&mut byte).ok()?;
        size = (size << 8) | u64::from(byte[0]);
        unknown &= byte[0] == 0xFF;
    }
    let payload = at.checked_add((id_len + size_len) as u64)?;
    let end = if unknown {
        limit
    } else {
        payload.checked_add(size)?
    };
    (end <= limit).then_some((id, payload, end))
}
