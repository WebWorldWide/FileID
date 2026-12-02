//! Program tables: PAT and PMT, enough to find the first video stream.

use super::packet::Framing;
use crate::io::BoundedReader;
use crate::{Codec, Error, Result};
use std::io::{Read, Seek};

const SCAN_PACKETS: u64 = 12_000;
const PAT_PID: u16 = 0;

pub struct VideoStream {
    pub pid: u16,
    pub codec: Option<Codec>,
}

fn section(payload: &[u8]) -> Option<&[u8]> {
    let pointer = usize::from(*payload.first()?);
    let body = payload.get(1 + pointer..)?;
    let length = usize::from(u16::from_be_bytes([*body.get(1)?, *body.get(2)?]) & 0x0FFF);
    body.get(..(3 + length).min(body.len()))
}

fn first_unit<R: Read + Seek>(
    r: &mut BoundedReader<R>,
    framing: Framing,
    pid_match: impl Fn(u16) -> bool,
) -> Result<Vec<u8>> {
    for i in 0..framing.packet_count(r.len()).min(SCAN_PACKETS) {
        let p = framing.read(r, i)?;
        if p.unit_start && pid_match(p.pid) {
            return Ok(p.payload().to_vec());
        }
    }
    Err(Error::Malformed("transport stream has no program table"))
}

pub fn pmt_pid<R: Read + Seek>(r: &mut BoundedReader<R>, framing: Framing) -> Result<u16> {
    let payload = first_unit(r, framing, |pid| pid == PAT_PID)?;
    let sec = section(&payload)
        .filter(|s| s.first() == Some(&0))
        .ok_or(Error::Malformed("bad program association table"))?;
    sec.get(8..sec.len().saturating_sub(4))
        .unwrap_or_default()
        .as_chunks::<4>()
        .0
        .iter()
        .map(|e| {
            (
                u16::from_be_bytes([e[0], e[1]]),
                u16::from_be_bytes([e[2], e[3]]) & 0x1FFF,
            )
        })
        .find(|(program, _)| *program != 0)
        .map(|(_, pid)| pid)
        .ok_or(Error::Malformed(
            "program association table lists no program",
        ))
}

pub fn video_stream<R: Read + Seek>(
    r: &mut BoundedReader<R>,
    framing: Framing,
    pmt: u16,
) -> Result<VideoStream> {
    let payload = first_unit(r, framing, |pid| pid == pmt)?;
    let sec = section(&payload)
        .filter(|s| s.first() == Some(&2))
        .ok_or(Error::Malformed("bad program map table"))?;
    let info_bytes = sec.get(10..12).ok_or(Error::Truncated)?;
    let program_info = usize::from(u16::from_be_bytes([info_bytes[0], info_bytes[1]]) & 0x0FFF);
    let mut rest = sec
        .get(12 + program_info..sec.len().saturating_sub(4))
        .ok_or(Error::Truncated)?;
    while rest.len() >= 5 {
        let kind = rest[0];
        let pid = u16::from_be_bytes([rest[1], rest[2]]) & 0x1FFF;
        let info = usize::from(u16::from_be_bytes([rest[3], rest[4]]) & 0x0FFF);
        let found = match kind {
            0x1B => Some(Some(Codec::H264)),
            0x24 => Some(Some(Codec::Hevc)),
            0x10 => Some(Some(Codec::Mpeg4)),
            0x01 | 0x02 => Some(Some(Codec::Other(*b"MPEG"))),
            0x06 => Some(None),
            _ => None,
        };
        if let Some(codec) = found {
            return Ok(VideoStream { pid, codec });
        }
        rest = rest.get(5 + info..).unwrap_or_default();
    }
    Err(Error::NoVideoTrack)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn section_respects_pointer_field_and_length() {
        let payload = [1, 9, 0, 0xB0, 3, 1, 2, 3, 99];
        assert_eq!(section(&payload), Some(&[0, 0xB0, 3, 1, 2, 3][..]));
        assert_eq!(section(&[200, 0]), None);
    }
}
