//! Transport-stream packet framing.

use std::io::{Read, Seek};

use crate::io::BoundedReader;
use crate::{Error, Result};

pub const SYNC: u8 = 0x47;
pub const PACKET: usize = 188;
const SYNC_CHECKS: u64 = 3;

#[derive(Clone, Copy, Debug)]
pub struct Framing {
    pub stride: u64,
    pub skip: u64,
}

pub struct Packet {
    pub pid: u16,
    pub unit_start: bool,
    pub random_access: bool,
    pub payload_start: usize,
    pub raw: [u8; PACKET],
}

impl Packet {
    pub fn parse(raw: [u8; PACKET]) -> Result<Self> {
        if raw[0] != SYNC {
            return Err(Error::Malformed("lost transport stream sync"));
        }
        let pid = u16::from(raw[1] & 0x1F) << 8 | u16::from(raw[2]);
        let adaptation = raw[3] & 0x20 != 0;
        let has_payload = raw[3] & 0x10 != 0;
        let mut payload_start = 4;
        let mut random_access = false;
        if adaptation {
            let len = usize::from(raw[4]);
            random_access = len > 0 && raw[5] & 0x40 != 0;
            payload_start = 5 + len;
        }
        if !has_payload || payload_start > PACKET {
            payload_start = PACKET;
        }
        Ok(Self {
            pid,
            unit_start: raw[1] & 0x40 != 0,
            random_access,
            payload_start,
            raw,
        })
    }

    pub fn payload(&self) -> &[u8] {
        &self.raw[self.payload_start..]
    }
}

pub fn detect<R: Read + Seek>(r: &mut BoundedReader<R>) -> Result<Framing> {
    for (stride, skip) in [(188u64, 0u64), (192, 4), (204, 0)] {
        let synced = (0..SYNC_CHECKS).all(|i| {
            let at = skip + i * stride;
            r.read_u8_at(at).is_ok_and(|b| b == SYNC) || (i > 0 && at >= r.len())
        });
        if synced && r.len() > skip {
            return Ok(Framing { stride, skip });
        }
    }
    Err(Error::UnknownContainer)
}

impl Framing {
    pub fn packet_count(&self, len: u64) -> u64 {
        len.saturating_sub(self.skip) / self.stride
    }

    pub fn read<R: Read + Seek>(&self, r: &mut BoundedReader<R>, index: u64) -> Result<Packet> {
        Packet::parse(r.read_array_at::<PACKET>(index * self.stride + self.skip)?)
    }

    pub fn position(&self, index: u64) -> u64 {
        index * self.stride + self.skip
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn adaptation_field_sets_payload_start_and_random_access() {
        let mut raw = [0xFFu8; PACKET];
        raw[..6].copy_from_slice(&[SYNC, 0x41, 0x00, 0x30, 7, 0x40]);
        let p = Packet::parse(raw).unwrap();
        assert_eq!(
            (p.pid, p.unit_start, p.random_access, p.payload_start),
            (0x100, true, true, 12)
        );
    }

    #[test]
    fn bad_sync_and_overlong_adaptation_are_handled() {
        let mut raw = [0u8; PACKET];
        assert!(matches!(Packet::parse(raw), Err(Error::Malformed(_))));
        raw[..5].copy_from_slice(&[SYNC, 0, 0x11, 0x30, 250]);
        assert!(Packet::parse(raw).unwrap().payload().is_empty());
    }
}
