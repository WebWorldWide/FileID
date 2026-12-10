use std::io::{Read, Seek};

use crate::input::Input;
use crate::text::{lossy_utf8, utf16_with_bom};
use crate::{Bad, Field, Res, Tag};

const FRAME_CAP: u64 = 1024 * 1024;
const HEAD_CAP: usize = 64 * 1024;

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Text,
    Txxx,
    Url,
    Wxxx,
    Comm,
    Priv,
    Mcdi,
    Pcnt,
    Popm,
    Apic,
}

const LEGACY: &[([u8; 3], [u8; 4])] = &[
    (*b"BUF", *b"RBUF"),
    (*b"CNT", *b"PCNT"),
    (*b"COM", *b"COMM"),
    (*b"CRA", *b"AENC"),
    (*b"EQU", *b"EQUA"),
    (*b"ETC", *b"ETCO"),
    (*b"GEO", *b"GEOB"),
    (*b"IPL", *b"IPLS"),
    (*b"LNK", *b"LINK"),
    (*b"MCI", *b"MCDI"),
    (*b"MLL", *b"MLLT"),
    (*b"PCS", *b"PCST"),
    (*b"PIC", *b"APIC"),
    (*b"POP", *b"POPM"),
    (*b"REV", *b"RVRB"),
    (*b"RVA", *b"RVAD"),
    (*b"SLT", *b"SYLT"),
    (*b"STC", *b"SYTC"),
    (*b"TAL", *b"TALB"),
    (*b"TBP", *b"TBPM"),
    (*b"TCM", *b"TCOM"),
    (*b"TCO", *b"TCON"),
    (*b"TCR", *b"TCOP"),
    (*b"TDA", *b"TDAT"),
    (*b"TDY", *b"TDLY"),
    (*b"TEN", *b"TENC"),
    (*b"TFT", *b"TFLT"),
    (*b"TIM", *b"TIME"),
    (*b"TKE", *b"TKEY"),
    (*b"TLA", *b"TLAN"),
    (*b"TLE", *b"TLEN"),
    (*b"TMT", *b"TMED"),
    (*b"TOA", *b"TOPE"),
    (*b"TOF", *b"TOFN"),
    (*b"TOL", *b"TOLY"),
    (*b"TOR", *b"TORY"),
    (*b"TOT", *b"TOAL"),
    (*b"TP1", *b"TPE1"),
    (*b"TP2", *b"TPE2"),
    (*b"TP3", *b"TPE3"),
    (*b"TP4", *b"TPE4"),
    (*b"TPA", *b"TPOS"),
    (*b"TPB", *b"TPUB"),
    (*b"TRC", *b"TSRC"),
    (*b"TRD", *b"TRDA"),
    (*b"TRK", *b"TRCK"),
    (*b"TS2", *b"TSO2"),
    (*b"TSA", *b"TSOA"),
    (*b"TSC", *b"TSOC"),
    (*b"TSI", *b"TSIZ"),
    (*b"TSP", *b"TSOP"),
    (*b"TSS", *b"TSSE"),
    (*b"TST", *b"TSOT"),
    (*b"TT1", *b"TIT1"),
    (*b"TT2", *b"TIT2"),
    (*b"TT3", *b"TIT3"),
    (*b"TXT", *b"TEXT"),
    (*b"TXX", *b"TXXX"),
    (*b"TYE", *b"TYER"),
    (*b"UFI", *b"UFID"),
    (*b"ULT", *b"USLT"),
    (*b"WAF", *b"WOAF"),
    (*b"WAR", *b"WOAR"),
    (*b"WAS", *b"WOAS"),
    (*b"WCM", *b"WCOM"),
    (*b"WCP", *b"WCOP"),
    (*b"WPB", *b"WPUB"),
    (*b"WXX", *b"WXXX"),
];

fn kind(id: [u8; 4]) -> Option<Kind> {
    Some(match &id {
        b"IPLS" | b"TALB" | b"TBPM" | b"TCOM" | b"TCON" | b"TCOP" | b"TDAT" | b"TDEN" | b"TDLY" | b"TDOR" | b"TDRC"
        | b"TDRL" | b"TDTG" | b"TENC" | b"TEXT" | b"TFLT" | b"TIME" | b"TIPL" | b"TIT1" | b"TIT2" | b"TIT3"
        | b"TKEY" | b"TLAN" | b"TLEN" | b"TMCL" | b"TMED" | b"TMOO" | b"TOAL" | b"TOFN" | b"TOLY" | b"TOPE"
        | b"TORY" | b"TOWN" | b"TPE1" | b"TPE2" | b"TPE3" | b"TPE4" | b"TPOS" | b"TPRO" | b"TPUB" | b"TRCK"
        | b"TRDA" | b"TRSN" | b"TRSO" | b"TSIZ" | b"TSOA" | b"TSOP" | b"TSOT" | b"TSRC" | b"TSSE" | b"TSST"
        | b"TYER" | b"GRP1" | b"MVIN" | b"MVNM" | b"TCAT" | b"TDES" | b"TGID" | b"TKWD" | b"TSO2" | b"TSOC"
        | b"WFED" => Kind::Text,
        b"WCOM" | b"WCOP" | b"WOAF" | b"WOAR" | b"WOAS" | b"WORS" | b"WPAY" | b"WPUB" => Kind::Url,
        b"TXXX" => Kind::Txxx,
        b"WXXX" => Kind::Wxxx,
        b"COMM" | b"USLT" => Kind::Comm,
        b"PRIV" => Kind::Priv,
        b"MCDI" => Kind::Mcdi,
        b"PCNT" => Kind::Pcnt,
        b"POPM" => Kind::Popm,
        b"APIC" => Kind::Apic,
        _ => return None,
    })
}

fn field_of(id: [u8; 4]) -> Option<Field> {
    match &id {
        b"TIT2" => Some(Field::Title),
        b"TPE1" => Some(Field::Artist),
        b"TPE2" => Some(Field::AlbumArtist),
        b"TALB" => Some(Field::Album),
        _ => None,
    }
}

fn valid_frame_id(id: &[u8]) -> bool {
    id.iter().all(|b| b.is_ascii_digit() || b.is_ascii_uppercase())
}

#[derive(Clone, Copy)]
enum Encoding {
    Latin1,
    Utf16Bom,
    Utf16Be,
    Utf8,
}

impl Encoding {
    fn parse(b: u8) -> Option<Self> {
        match b {
            0 => Some(Self::Latin1),
            1 => Some(Self::Utf16Bom),
            2 => Some(Self::Utf16Be),
            3 => Some(Self::Utf8),
            _ => None,
        }
    }
}

/// Latin-1 text without its control characters.
fn latin1(raw: &[u8]) -> String {
    if raw.iter().all(|b| (0x20..0x80).contains(b)) {
        // All printable ASCII, so valid UTF-8 as it stands.
        return String::from_utf8(raw.to_vec()).unwrap_or_default();
    }
    let mut out = String::with_capacity(raw.len() * 2);
    out.extend(raw.iter().filter(|b| **b > 0x1f).map(|b| char::from(*b)));
    out
}

struct Data<'a> {
    buf: &'a [u8],
    pos: usize,
}

impl Data<'_> {
    fn avail(&self) -> usize {
        self.buf.len() - self.pos
    }

    fn byte(&mut self) -> Res<u8> {
        let b = *self.buf.get(self.pos).ok_or(Bad)?;
        self.pos += 1;
        Ok(b)
    }

    fn scan(&mut self, align: usize, scan_len: usize) -> &[u8] {
        let start = self.pos;
        let remaining = self.buf.len() - start;
        let end = start + remaining.min(scan_len);
        if remaining < align || scan_len < align {
            self.pos = end;
            return &self.buf[start..end];
        }
        if align == 1 {
            self.pos = start
                + self.buf[start..end]
                    .iter()
                    .position(|b| *b == 0)
                    .map_or(end - start, |k| k + 1);
            return &self.buf[start..self.pos];
        }
        let mut i = start;
        let mut j = start + align;
        while j < end {
            if self.buf[i..j].iter().all(|b| *b == 0) {
                break;
            }
            j += align;
            i += align;
        }
        self.pos = j.min(self.buf.len());
        &self.buf[start..self.pos]
    }

    fn text(&mut self, enc: Encoding, scan_len: usize) -> String {
        match enc {
            Encoding::Latin1 => latin1(self.scan(1, scan_len)),
            Encoding::Utf8 => {
                let raw = self.scan(1, scan_len);
                let mut end = raw.len();
                while end > 0 && raw[end - 1] == 0 {
                    end -= 1;
                }
                lossy_utf8(&raw[..end])
            }
            Encoding::Utf16Bom | Encoding::Utf16Be => {
                let raw = self.scan(2, scan_len);
                let mut end = raw.len();
                while end > 1 && raw[end - 2] == 0 && raw[end - 1] == 0 {
                    end -= 2;
                }
                utf16_with_bom(&raw[..end])
            }
        }
    }
}

struct Body<'a, R> {
    inp: &'a mut Input<R>,
    pos: u64,
    size: u64,
    read: u64,
    unsync: bool,
    last: u8,
}

impl<R: Read + Seek> Body<'_, R> {
    fn avail(&self) -> u64 {
        self.size - self.read
    }

    fn raw_byte(&mut self) -> Res<u8> {
        if self.avail() < 1 {
            return Err(Bad);
        }
        let b = self.inp.byte(self.pos).ok_or(Bad)?;
        self.read += 1;
        self.pos += 1;
        Ok(b)
    }

    fn byte(&mut self) -> Res<u8> {
        if !self.unsync {
            return self.raw_byte();
        }
        let last = self.last;
        let mut b = self.raw_byte()?;
        if last == 0xff && b == 0 {
            b = self.raw_byte()?;
        }
        self.last = b;
        Ok(b)
    }

    /// `N` bytes; without unsynchronisation, copied straight from the block when it holds them.
    fn arr<const N: usize>(&mut self) -> Res<[u8; N]> {
        let mut out = [0u8; N];
        if !self.unsync
            && self.avail() >= N as u64
            && let Some(held) = self.inp.held(self.pos, N)
        {
            out.copy_from_slice(held);
            self.read += N as u64;
            self.pos += N as u64;
            return Ok(out);
        }
        for slot in &mut out {
            *slot = self.byte()?;
        }
        Ok(out)
    }

    fn be16(&mut self) -> Res<u16> {
        Ok(u16::from_be_bytes(self.arr()?))
    }

    fn be24(&mut self) -> Res<u32> {
        let [a, b, c] = self.arr()?;
        Ok(u32::from_be_bytes([0, a, b, c]))
    }

    fn be32(&mut self) -> Res<u32> {
        Ok(u32::from_be_bytes(self.arr()?))
    }

    fn quad(&mut self) -> Res<[u8; 4]> {
        self.arr()
    }

    fn triple(&mut self) -> Res<[u8; 3]> {
        self.arr()
    }

    fn syncsafe(&mut self, bits: u32) -> Res<u32> {
        let mut result = 0u32;
        let mut done = 0;
        while done < bits {
            let next = (bits - done).min(7);
            done += next;
            let mask = (1u32 << next) - 1;
            result |= (u32::from(self.byte()?) & mask) << (bits - done);
        }
        Ok(result)
    }

    fn ignore(&mut self, n: u64) -> Res<()> {
        if self.avail() < n || self.pos.checked_add(n).ok_or(Bad)? > self.inp.len() {
            return Err(Bad);
        }
        self.read += n;
        self.pos += n;
        Ok(())
    }

    fn exact(&mut self, n: usize) -> Res<Vec<u8>> {
        if self.avail() < n as u64 {
            return Err(Bad);
        }
        if !self.unsync {
            let v = self.inp.read(self.pos, n).ok_or(Bad)?;
            self.read += n as u64;
            self.pos += n as u64;
            return Ok(v);
        }
        let mut buf = self.inp.read(self.pos, n).ok_or(Bad)?;
        self.read += n as u64;
        self.pos += n as u64;
        let len = buf.len();
        if len == 0 {
            return Ok(buf);
        }
        let mut src = usize::from(self.last == 0xff && buf[0] == 0);
        let mut dst = 0;
        self.last = buf[len - 1];
        while src + 1 < len {
            buf[dst] = buf[src];
            dst += 1;
            src += 1;
            if buf[src - 1] == 0xff && buf[src] == 0 {
                src += 1;
            }
        }
        if src < len {
            buf[dst] = buf[src];
            dst += 1;
        }
        while dst < len {
            buf[dst] = self.byte()?;
            dst += 1;
        }
        Ok(buf)
    }
}

fn unsync_in_place(buf: &mut Vec<u8>) {
    let len = buf.len();
    if len == 0 {
        return;
    }
    let mut src = 0;
    let mut dst = 0;
    while src + 1 < len {
        buf[dst] = buf[src];
        dst += 1;
        src += 1;
        if buf[src - 1] == 0xff && buf[src] == 0 {
            src += 1;
        }
    }
    if src < len {
        buf[dst] = buf[src];
        dst += 1;
    }
    buf.truncate(dst);
}

struct Header {
    major: u8,
    size: u32,
    unsync: bool,
    ext: bool,
}

fn syncsafe_bytes(b: [u8; 4]) -> u32 {
    (u32::from(b[0] & 0x7f) << 21)
        | (u32::from(b[1] & 0x7f) << 14)
        | (u32::from(b[2] & 0x7f) << 7)
        | u32::from(b[3] & 0x7f)
}

/// Reads the ID3v2 tag at `start`. Returns the tags of interest and the offset just past the tag.
pub(crate) fn read<R: Read + Seek>(inp: &mut Input<R>, start: u64) -> Res<(Vec<Tag>, u64)> {
    let mut tags = Vec::new();
    let end = read_into(inp, start, &mut tags)?;
    Ok((tags, end))
}

/// Like `read`, appending to `tags`; on an error `tags` is left as it was.
pub(crate) fn read_into<R: Read + Seek>(inp: &mut Input<R>, start: u64, tags: &mut Vec<Tag>) -> Res<u64> {
    let before = tags.len();
    let out = read_tag(inp, start, tags);
    if out.is_err() {
        tags.truncate(before);
    }
    out
}

fn read_tag<R: Read + Seek>(inp: &mut Input<R>, start: u64, tags: &mut Vec<Tag>) -> Res<u64> {
    let mut h = [0u8; 10];
    inp.fill(start, &mut h).ok_or(Bad)?;
    if &h[..3] != b"ID3" {
        return Err(Bad);
    }
    let (major, minor, flags) = (h[3], h[4], h[5]);
    let size = syncsafe_bytes([h[6], h[7], h[8], h[9]]);
    if major == 0xff || minor == 0xff || !(2..=4).contains(&major) {
        return Err(Bad);
    }
    if major == 2 && flags & 0x40 != 0 {
        return Err(Bad);
    }
    let header = Header {
        major,
        size,
        unsync: flags & 0x80 != 0,
        ext: major >= 3 && flags & 0x40 != 0,
    };
    let mut body = Body {
        inp,
        pos: start + 10,
        size: u64::from(header.size),
        read: 0,
        unsync: header.unsync && header.major < 4,
        last: 0,
    };
    read_body(&mut body, &header, tags)?;
    let end = start + 10 + u64::from(header.size);
    if end > body.inp.len() {
        return Err(Bad);
    }
    Ok(end)
}

fn read_body<R: Read + Seek>(r: &mut Body<'_, R>, h: &Header, tags: &mut Vec<Tag>) -> Res<()> {
    if h.ext {
        if h.major == 3 {
            let size = r.be32()?;
            let flags = r.be16()?;
            let _padding = r.be32()?;
            if !(size == 6 || size == 10) {
                return Err(Bad);
            }
            if size == 10 && flags & 0x8000 != 0 {
                r.be32()?;
            }
        } else {
            r.syncsafe(28)?;
            if r.byte()? != 1 {
                return Err(Bad);
            }
            let flags = r.byte()?;
            if flags & 0x40 != 0 && r.byte()? != 1 {
                return Err(Bad);
            }
            if flags & 0x20 != 0 {
                if r.byte()? != 5 {
                    return Err(Bad);
                }
                r.syncsafe(32)?;
            }
            if flags & 0x10 != 0 {
                if r.byte()? != 1 {
                    return Err(Bad);
                }
                r.byte()?;
            }
        }
    }
    let min_frame = if h.major == 2 { 6 } else { 10 };
    loop {
        if !frame(r, h.major, tags)? {
            break;
        }
        if r.avail() < min_frame {
            break;
        }
    }
    Ok(())
}

/// Returns false at padding.
fn frame<R: Read + Seek>(r: &mut Body<'_, R>, major: u8, tags: &mut Vec<Tag>) -> Res<bool> {
    let (id, mut size, flags) = match major {
        2 => {
            let id3 = r.triple()?;
            if !valid_frame_id(&id3) {
                return Ok(false);
            }
            let size = u64::from(r.be24()?);
            let modern = LEGACY.iter().find(|(l, _)| *l == id3).map(|(_, m)| *m);
            match modern.filter(|m| kind(*m).is_some()) {
                Some(m) => (m, size, 0u16),
                None => {
                    r.ignore(size)?;
                    return Ok(true);
                }
            }
        }
        3 => {
            let id = r.quad()?;
            if !valid_frame_id(&id) {
                return Ok(false);
            }
            let size = u64::from(r.be32()?);
            let flags = r.be16()?;
            if flags & 0x1f1f != 0 {
                return Err(Bad);
            }
            (id, size, flags)
        }
        _ => {
            let id = r.quad()?;
            if !valid_frame_id(&id) {
                return Ok(false);
            }
            let size = u64::from(syncsafe_bytes(r.arr()?));
            let flags = r.be16()?;
            if flags & 0x8fb0 != 0 {
                return Err(Bad);
            }
            (id, size, flags)
        }
    };
    let Some(kind) = kind(id) else {
        if major != 2 {
            r.ignore(size)?;
            return Ok(true);
        }
        return Err(Bad);
    };
    match major {
        3 => {
            if flags & 0x80 != 0 || flags & 0x4 != 0 {
                r.ignore(size)?;
                return Err(Bad);
            }
            if size >= 1 && flags & 0x20 != 0 {
                r.byte()?;
                size -= 1;
            }
        }
        4 => {
            if flags & 0x8 != 0 || flags & 0x4 != 0 {
                r.ignore(size)?;
                return Err(Bad);
            }
            if size >= 1 && flags & 0x40 != 0 {
                r.byte()?;
                size -= 1;
            }
            if size >= 4 && flags & 0x1 != 0 {
                r.syncsafe(28)?;
                size -= 4;
            }
        }
        _ => {}
    }
    if size == 0 {
        return Ok(true);
    }
    let flagged_unsync = major == 4 && flags & 0x2 != 0;
    if size > FRAME_CAP && (kind == Kind::Text || r.unsync || flagged_unsync) {
        return Err(Bad);
    }
    if !r.unsync
        && !flagged_unsync
        && r.avail() >= size
        && let Some(held) = r.inp.held(r.pos, size as usize)
    {
        parse_frame(kind, id, held, held.len(), tags)?;
        r.read += size;
        r.pos += size;
        return Ok(true);
    }
    let (mut data, full_len) = if size > FRAME_CAP {
        let head = r.inp.read(r.pos, HEAD_CAP).ok_or(Bad)?;
        r.ignore(size)?;
        (head, size as usize)
    } else {
        let d = r.exact(size as usize)?;
        let n = d.len();
        (d, n)
    };
    let full_len = if flagged_unsync {
        unsync_in_place(&mut data);
        data.len()
    } else {
        full_len
    };
    parse_frame(kind, id, &data, full_len, tags)?;
    Ok(true)
}

fn parse_frame(kind: Kind, id: [u8; 4], data: &[u8], full_len: usize, tags: &mut Vec<Tag>) -> Res<()> {
    let mut d = Data { buf: data, pos: 0 };
    match kind {
        Kind::Text => {
            let enc = Encoding::parse(d.byte()?).ok_or(Bad)?;
            let field = field_of(id);
            while d.avail() > 0 {
                let n = d.avail();
                let value = d.text(enc, n);
                if let Some(field) = field {
                    crate::keep(tags, Tag::text(field, value));
                }
            }
        }
        Kind::Txxx | Kind::Wxxx => {
            Encoding::parse(d.byte()?).ok_or(Bad)?;
        }
        Kind::Comm => {
            Encoding::parse(d.byte()?).ok_or(Bad)?;
            if d.avail() < 3 {
                return Err(Bad);
            }
        }
        Kind::Pcnt => {
            if !(4..=8).contains(&full_len) {
                return Err(Bad);
            }
        }
        Kind::Popm => {
            let n = d.avail();
            d.text(Encoding::Latin1, n);
            if full_len > data.len() {
                return Ok(());
            }
            d.byte()?;
        }
        Kind::Apic => {
            Encoding::parse(d.byte()?).ok_or(Bad)?;
            let n = d.avail();
            d.text(Encoding::Latin1, n);
            if full_len > data.len() {
                return Ok(());
            }
            d.byte()?;
        }
        Kind::Url | Kind::Priv | Kind::Mcdi => {}
    }
    Ok(())
}
