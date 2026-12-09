use std::collections::BTreeMap;
use std::io::{Cursor, Read, Seek};

use crate::flac;
use crate::input::{Cur, Input};
use crate::{Bad, Field, Res, Tag};

const MARKER: &[u8; 4] = b"OggS";
const HEADER_SIZE: usize = 27;
const PAGE_MAX: u64 = (HEADER_SIZE + 255 + 255 * 255) as u64;
const MAX_PACKET: usize = 16 * 1024 * 1024;
const MAX_STREAMS: usize = 256;
/// Page bytes hashed while hunting for a valid page in one file; a real file needs a few hundred KiB.
const PAGE_BUDGET: u64 = 256 * 1024 * 1024;

pub(crate) fn vorbis_comment(s: &str) -> Option<Tag> {
    let (key, value) = s.split_once('=')?;
    let field = match key.to_lowercase().as_str() {
        "title" => Field::Title,
        "artist" => Field::Artist,
        "albumartist" | "album artist" => Field::AlbumArtist,
        "album" => Field::Album,
        _ => return None,
    };
    Some(Tag::text(field, value.to_owned()))
}

/// `CRC[k][b]` is the CRC (polynomial 0x04c11db7, MSB first, no reflection) of byte `b` followed by `k` zero bytes,
/// so eight bytes fold in one step.
static CRC: [[u32; 256]; 8] = {
    let mut t = [[0u32; 256]; 8];
    let mut i = 0;
    while i < 256 {
        let mut crc = (i as u32) << 24;
        let mut bit = 0;
        while bit < 8 {
            crc = if crc & 0x8000_0000 != 0 {
                (crc << 1) ^ 0x04c1_1db7
            } else {
                crc << 1
            };
            bit += 1;
        }
        t[0][i] = crc;
        i += 1;
    }
    let mut k = 1;
    while k < 8 {
        let mut i = 0;
        while i < 256 {
            let prev = t[k - 1][i];
            t[k][i] = (prev << 8) ^ t[0][(prev >> 24) as usize];
            i += 1;
        }
        k += 1;
    }
    t
};

fn crc32(mut crc: u32, data: &[u8]) -> u32 {
    let (chunks, rest) = data.as_chunks::<8>();
    for b in chunks {
        let c = crc ^ u32::from_be_bytes([b[0], b[1], b[2], b[3]]);
        crc = CRC[7][(c >> 24) as usize]
            ^ CRC[6][((c >> 16) & 0xff) as usize]
            ^ CRC[5][((c >> 8) & 0xff) as usize]
            ^ CRC[4][(c & 0xff) as usize]
            ^ CRC[3][usize::from(b[4])]
            ^ CRC[2][usize::from(b[5])]
            ^ CRC[1][usize::from(b[6])]
            ^ CRC[0][usize::from(b[7])];
    }
    rest.iter()
        .fold(crc, |c, &b| (c << 8) ^ CRC[0][usize::from((c >> 24) as u8 ^ b)])
}

enum PageErr {
    Io,
    Corrupt,
}

struct Page {
    serial: u32,
    sequence: u32,
    is_first: bool,
    is_continuation: bool,
    lens: Vec<u16>,
    body: Vec<u8>,
}

impl Page {
    fn first_packet(&self) -> Option<&[u8]> {
        self.lens.first().map(|l| &self.body[..usize::from(*l)])
    }
}

fn try_next_page<R: Read + Seek>(c: &mut Cur<'_, R>, budget: &mut u64) -> Result<Page, PageErr> {
    let io = |_| PageErr::Io;
    let mut marker = u32::from_be_bytes(c.arr().map_err(io)?);
    while marker.to_be_bytes() != *MARKER {
        marker = (marker << 8) | u32::from(c.u8().map_err(io)?);
    }
    let sync_pos = c.pos;
    let mut header = [0u8; HEADER_SIZE];
    header[..4].copy_from_slice(MARKER);
    header[4..].copy_from_slice(&c.arr::<{ HEADER_SIZE - 4 }>().map_err(io)?);
    if header[4] != 0 || header[5] & 0xf8 != 0 {
        return Err(PageErr::Corrupt);
    }
    let flags = header[5];
    let sequence = u32::from_le_bytes([header[18], header[19], header[20], header[21]]);
    let serial = u32::from_le_bytes([header[14], header[15], header[16], header[17]]);
    let crc = u32::from_le_bytes([header[22], header[23], header[24], header[25]]);
    let n_segments = usize::from(header[26]);
    header[22..26].copy_from_slice(&[0; 4]);
    let mut calc = crc32(0, &header);
    let mut body_len = 0usize;
    let mut packet_len = 0u16;
    let mut lens = Vec::new();
    let segments = c.bytes(n_segments as u64).map_err(io)?;
    calc = crc32(calc, &segments);
    for seg in segments {
        body_len += usize::from(seg);
        packet_len += u16::from(seg);
        if seg < 255 {
            lens.push(packet_len);
            packet_len = 0;
        }
    }
    *budget = budget.checked_sub(body_len as u64 + 27).ok_or(PageErr::Io)?;
    let body = c.bytes(body_len as u64).map_err(io)?;
    calc = crc32(calc, &body);
    if calc != crc {
        c.pos = sync_pos;
        return Err(PageErr::Corrupt);
    }
    Ok(Page {
        serial,
        sequence,
        is_first: flags & 2 != 0,
        is_continuation: flags & 1 != 0,
        lens,
        body,
    })
}

fn next_page<R: Read + Seek>(c: &mut Cur<'_, R>, budget: &mut u64) -> Res<Page> {
    loop {
        match try_next_page(c, budget) {
            Ok(p) => return Ok(p),
            Err(PageErr::Io) => return Err(Bad),
            Err(PageErr::Corrupt) => {}
        }
    }
}

enum Kind {
    Flac,
    Vorbis,
    Opus { need_comment: bool },
    Null,
}

enum Mapped {
    Stream,
    Side(Vec<Tag>),
    Other,
}

struct Stream {
    kind: Kind,
    part: Vec<u8>,
    prev_seq: Option<u32>,
    has_packets: bool,
}

fn mem(bytes: Vec<u8>) -> Option<Input<Cursor<Vec<u8>>>> {
    Input::new(Cursor::new(bytes))
}

fn detect(buf: &[u8]) -> Res<Kind> {
    if let Some(k) = detect_flac(buf)? {
        return Ok(k);
    }
    if detect_vorbis(buf) {
        return Ok(Kind::Vorbis);
    }
    if detect_opus(buf) {
        return Ok(Kind::Opus { need_comment: true });
    }
    Ok(Kind::Null)
}

fn detect_flac(buf: &[u8]) -> Res<Option<Kind>> {
    if buf.len() != 51 || buf[0] != 0x7f || &buf[1..5] != b"FLAC" || buf[5] != 1 || &buf[9..13] != b"fLaC" {
        return Ok(None);
    }
    let block_type = buf[13] & 0x7f;
    let len = u32::from_be_bytes([0, buf[14], buf[15], buf[16]]);
    if block_type != 0 || len != 34 {
        return Ok(None);
    }
    let mut inp = mem(buf[17..].to_vec()).ok_or(Bad)?;
    let mut c = Cur::new(&mut inp, 0);
    flac::stream_info_check(&mut c)?;
    Ok(Some(Kind::Flac))
}

fn detect_vorbis(buf: &[u8]) -> bool {
    if buf.len() != 30 || buf[0] != 1 || &buf[1..7] != b"vorbis" {
        return false;
    }
    let version = u32::from_le_bytes([buf[7], buf[8], buf[9], buf[10]]);
    let sample_rate = u32::from_le_bytes([buf[12], buf[13], buf[14], buf[15]]);
    let (bs0, bs1) = (buf[28] & 0x0f, buf[28] >> 4);
    version == 0
        && buf[11] != 0
        && sample_rate != 0
        && (6..=13).contains(&bs0)
        && (6..=13).contains(&bs1)
        && bs0 <= bs1
        && buf[29] == 1
}

fn detect_opus(buf: &[u8]) -> bool {
    if buf.len() < 19 || &buf[..8] != b"OpusHead" || buf[8] > 0x0f || buf[9] == 0 {
        return false;
    }
    matches!((buf[18], buf[9]), (0, 1 | 2) | (1, 1..=8))
}

impl Stream {
    fn map(&mut self, packet: &[u8]) -> Res<Mapped> {
        match &mut self.kind {
            Kind::Null => Ok(Mapped::Other),
            Kind::Vorbis => {
                let t = *packet.first().ok_or(Bad)?;
                if t & 1 == 0 {
                    return Ok(Mapped::Stream);
                }
                if packet.len() < 7 || &packet[1..7] != b"vorbis" {
                    return Err(Bad);
                }
                match t {
                    3 => Ok(Mapped::Side(comment_tags(packet, 7)?)),
                    5 => Ok(Mapped::Other),
                    _ => Ok(Mapped::Other),
                }
            }
            Kind::Opus { need_comment } => {
                if !*need_comment {
                    return Ok(Mapped::Stream);
                }
                if packet.len() < 8 {
                    return Err(Bad);
                }
                if &packet[..8] == b"OpusTags" {
                    let tags = comment_tags(packet, 8)?;
                    *need_comment = false;
                    Ok(Mapped::Side(tags))
                } else {
                    Ok(Mapped::Other)
                }
            }
            Kind::Flac => {
                let t = *packet.first().ok_or(Bad)?;
                if t == 0xff {
                    return Ok(Mapped::Stream);
                }
                if t == 0x00 || t == 0x80 {
                    return Ok(Mapped::Other);
                }
                let mut inp = mem(packet.to_vec()).ok_or(Bad)?;
                let mut c = Cur::new(&mut inp, 0);
                c.u8()?;
                let block_type = t & 0x7f;
                c.be24()?;
                match block_type {
                    4 => {
                        let mut tags = Vec::new();
                        flac::comments(&mut c, &mut tags)?;
                        Ok(Mapped::Side(tags))
                    }
                    6 => {
                        flac::picture(&mut c)?;
                        Ok(Mapped::Side(Vec::new()))
                    }
                    _ => Ok(Mapped::Other),
                }
            }
        }
    }

    fn read_page(&mut self, page: &Page, side: &mut Vec<Vec<Tag>>) -> Res<()> {
        let mut part_len = self.part.len();
        if let Some(prev) = self.prev_seq
            && (page.sequence < prev || page.sequence - prev > 1)
        {
            part_len = 0;
        }
        self.prev_seq = Some(page.sequence);
        if !page.is_continuation && part_len > 0 {
            part_len = 0;
        }
        self.part.truncate(part_len);
        let mut data: &[u8] = &page.body;
        let mut lens = page.lens.iter();
        if page.is_continuation && part_len == 0 {
            if page.lens.is_empty() {
                return Ok(());
            }
            let first = usize::from(*lens.next().unwrap_or(&0));
            data = &data[first..];
        }
        for len in lens {
            let (buf, rest) = data.split_at(usize::from(*len));
            data = rest;
            let packet = if self.part.is_empty() {
                buf.to_vec()
            } else {
                let mut p = std::mem::take(&mut self.part);
                p.extend_from_slice(buf);
                p
            };
            match self.map(&packet) {
                Ok(Mapped::Stream) => self.has_packets = true,
                Ok(Mapped::Side(tags)) => side.push(tags),
                Ok(Mapped::Other) | Err(Bad) => {}
            }
        }
        if !data.is_empty() {
            if self.part.len() + data.len() > MAX_PACKET {
                return Err(Bad);
            }
            self.part.extend_from_slice(data);
        }
        Ok(())
    }
}

fn comment_tags(packet: &[u8], skip: usize) -> Res<Vec<Tag>> {
    let mut inp = mem(packet.to_vec()).ok_or(Bad)?;
    let mut c = Cur::new(&mut inp, skip as u64);
    let mut tags = Vec::new();
    flac::comments(&mut c, &mut tags)?;
    Ok(tags)
}

/// `at` is the offset of the first `OggS`. Returns the tags of the first metadata packet.
pub(crate) fn read<R: Read + Seek>(inp: &mut Input<R>, at: u64) -> Res<Vec<Tag>> {
    let total = inp.len();
    let mut budget = PAGE_BUDGET;
    let mut c = Cur::new(inp, at);
    let mut page = try_next_page(&mut c, &mut budget).map_err(|_| Bad)?;
    if !page.is_first {
        return Err(Bad);
    }
    let mut streams: BTreeMap<u32, Stream> = BTreeMap::new();
    let mut byte_range_start = c.pos;
    loop {
        if !page.is_first {
            break;
        }
        byte_range_start = c.pos;
        if let Some(pkt) = page.first_packet() {
            let kind = detect(pkt)?;
            if !streams.contains_key(&page.serial) && streams.len() >= MAX_STREAMS {
                return Err(Bad);
            }
            streams.insert(
                page.serial,
                Stream {
                    kind,
                    part: Vec::new(),
                    prev_seq: None,
                    has_packets: false,
                },
            );
        }
        page = try_next_page(&mut c, &mut budget).map_err(|_| Bad)?;
    }
    let mut first: Option<Vec<Tag>> = None;
    loop {
        if let Some(stream) = streams.get_mut(&page.serial) {
            let mut side = Vec::new();
            stream.read_page(&page, &mut side)?;
            if first.is_none() {
                first = side.into_iter().next();
            }
            if stream.has_packets {
                break;
            }
        }
        byte_range_start = c.pos;
        page = try_next_page(&mut c, &mut budget).map_err(|_| Bad)?;
    }
    probe_stream_end(&mut c, &streams, byte_range_start, total, &mut budget)?;
    Ok(first.unwrap_or_default())
}

fn scan_stream_end<R: Read + Seek>(
    c: &mut Cur<'_, R>,
    mut serial: u32,
    streams: &BTreeMap<u32, Stream>,
    end: u64,
    budget: &mut u64,
) -> bool {
    let saved_end = c.end;
    c.end = end.min(saved_end).max(c.pos);
    let mut found = false;
    loop {
        if !streams.contains_key(&serial) {
            break;
        }
        found = true;
        match next_page(c, budget) {
            Ok(p) => serial = p.serial,
            Err(_) => break,
        }
    }
    c.end = saved_end;
    found
}

fn probe_stream_end<R: Read + Seek>(
    c: &mut Cur<'_, R>,
    streams: &BTreeMap<u32, Stream>,
    start: u64,
    total: u64,
    budget: &mut u64,
) -> Res<()> {
    let linear = streams.len() as u64 * PAGE_MAX;
    c.pos = if total >= linear && start <= total - linear {
        total - linear
    } else {
        start
    };
    let page = next_page(c, budget)?;
    let mut found = scan_stream_end(c, page.serial, streams, total, budget);
    if !found {
        let (mut lo, mut hi) = (start, total);
        loop {
            let mid = (hi + lo) / 2;
            c.pos = mid;
            let Ok(p) = next_page(c, budget) else { break };
            if streams.contains_key(&p.serial) {
                lo = mid;
            } else {
                hi = mid;
            }
            if hi - lo < linear {
                break;
            }
        }
        c.pos = lo;
        let page = next_page(c, budget)?;
        found = scan_stream_end(c, page.serial, streams, hi, budget);
    }
    let _ = found;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::crc32;

    fn bitwise(mut crc: u32, data: &[u8]) -> u32 {
        for &byte in data {
            crc ^= u32::from(byte) << 24;
            for _ in 0..8 {
                crc = if crc & 0x8000_0000 != 0 {
                    (crc << 1) ^ 0x04c1_1db7
                } else {
                    crc << 1
                };
            }
        }
        crc
    }

    #[test]
    fn eight_byte_crc_matches_the_bitwise_definition() {
        let mut x = 0x9E37_79B9_7F4A_7C15u64;
        let data: Vec<u8> = (0..4099)
            .map(|_| {
                x ^= x << 13;
                x ^= x >> 7;
                x ^= x << 17;
                x as u8
            })
            .collect();
        for len in (0..64).chain([255, 1000, 4099]) {
            for start in [0, 1, 3, 7] {
                let slice = &data[start..start + len.min(data.len() - start)];
                for seed in [0, 0xFFFF_FFFF, 0x1234_5678] {
                    assert_eq!(crc32(seed, slice), bitwise(seed, slice), "len {len} start {start}");
                }
            }
        }
        assert_eq!(crc32(0, b"OggS"), bitwise(0, b"OggS"));
    }
}
