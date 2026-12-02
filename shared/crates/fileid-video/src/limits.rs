//! Hard bounds applied to every untrusted input.

use std::time::Duration;

pub const MAX_BOX_DEPTH: usize = 8;
pub const MAX_BOXES: usize = 100_000;
pub const MAX_SAMPLE_BYTES: u64 = 32 * 1024 * 1024;
pub const MAX_TABLE_ENTRIES: u64 = 4_000_000;
pub const MAX_DIMENSION: u32 = 16_384;
pub const MAX_PIXELS: u64 = 64 * 1024 * 1024;
pub const MAX_READ_BYTES: u64 = 64 * 1024 * 1024;
pub const MAX_METADATA_BYTES: u64 = 32 * 1024 * 1024;
pub const DEADLINE: Duration = Duration::from_secs(2);

pub fn check_dimensions(width: u32, height: u32) -> crate::Result<()> {
    if width == 0 || height == 0 {
        return Err(crate::Error::Malformed("zero frame dimension"));
    }
    if width > MAX_DIMENSION
        || height > MAX_DIMENSION
        || u64::from(width) * u64::from(height) > MAX_PIXELS
    {
        return Err(crate::Error::LimitExceeded("frame dimensions"));
    }
    Ok(())
}

pub fn check_table(entries: u64) -> crate::Result<usize> {
    if entries > MAX_TABLE_ENTRIES {
        return Err(crate::Error::LimitExceeded("table entries"));
    }
    Ok(entries as usize)
}
