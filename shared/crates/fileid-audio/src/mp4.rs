use std::io::{Read, Seek};

use crate::input::{Cur, Input};
use crate::text::{self, Fallback};
use crate::{Bad, Field, Res, Tag};

const EXTRA: u64 = 4;

#[derive(Clone, Copy)]
struct Hdr {
    kind: [u8; 4],
    atom_len: u64,
    data_len: u64,
}

fn header<R: Read + Seek>(c: &mut Cur<'_, R>) -> Res<Hdr> {
    let mut atom_len = u64::from(c.be32()?);
    let kind = c.arr::<4>()?;
    let data_len = match atom_len {
        0 => 0,
        1 => {
            atom_len = c.be64()?;
            if atom_len < 16 {
                return Err(Bad);
            }
            atom_len - 16
        }
        _ => {
            if atom_len < 8 {
                return Err(Bad);
            }
            atom_len - 8
        }
    };
    Ok(Hdr {
        kind,
        atom_len,
        data_len,
    })
}

struct Iter {
    len: Option<u64>,
    base: u64,
    next_pos: u64,
}

impl Iter {
    fn root<R: Read + Seek>(c: &Cur<'_, R>, total: u64) -> Self {
        Self {
            len: Some(total),
            base: c.pos,
            next_pos: c.pos,
        }
    }

    fn child<R: Read + Seek>(c: &Cur<'_, R>, h: Hdr) -> Self {
        Self {
            len: Some(h.data_len),
            base: c.pos,
            next_pos: c.pos,
        }
    }

    fn next<R: Read + Seek>(&mut self, c: &mut Cur<'_, R>) -> Res<Option<Hdr>> {
        if c.pos < self.next_pos {
            c.skip(self.next_pos - c.pos)?;
        } else if c.pos > self.next_pos {
            return Err(Bad);
        }
        if let Some(len) = self.len
            && self.next_pos - self.base >= len
        {
            return Ok(None);
        }
        let h = header(c)?;
        self.next_pos = match h.atom_len {
            0 => self.len.map_or(u64::MAX, |l| self.base.wrapping_add(l)),
            n => self.next_pos.wrapping_add(n),
        };
        Ok(Some(h))
    }
}

fn extra<R: Read + Seek>(c: &mut Cur<'_, R>) -> Res<(u8, u32)> {
    let v = c.u8()?;
    Ok((v, c.be24()?))
}

fn table<R: Read + Seek>(c: &mut Cur<'_, R>, count: u32, entry: u64) -> Res<()> {
    c.skip(u64::from(count).checked_mul(entry).ok_or(Bad)?)
}

fn mvhd<R: Read + Seek>(c: &mut Cur<'_, R>) -> Res<()> {
    let (version, _) = extra(c)?;
    match version {
        0 => c.skip(16)?,
        1 => c.skip(28)?,
        _ => return Err(Bad),
    }
    c.be32()?;
    c.be16()?;
    Ok(())
}

fn tkhd<R: Read + Seek>(c: &mut Cur<'_, R>) -> Res<()> {
    let (version, _) = extra(c)?;
    match version {
        0 => c.skip(20)?,
        1 => c.skip(32)?,
        _ => return Err(Bad),
    }
    c.be64()?;
    c.skip(6)
}

fn mdhd<R: Read + Seek>(c: &mut Cur<'_, R>) -> Res<u32> {
    let (version, _) = extra(c)?;
    let timescale = match version {
        0 => {
            c.skip(8)?;
            let t = c.be32()?;
            c.be32()?;
            t
        }
        1 => {
            c.skip(16)?;
            let t = c.be32()?;
            c.be64()?;
            t
        }
        _ => return Err(Bad),
    };
    c.be16()?;
    c.be16()?;
    Ok(timescale)
}

fn hdlr<R: Read + Seek>(c: &mut Cur<'_, R>, h: Hdr) -> Res<()> {
    extra(c)?;
    c.skip(20)?;
    c.skip(h.data_len.checked_sub(24).ok_or(Bad)?)
}

fn stsc<R: Read + Seek>(c: &mut Cur<'_, R>) -> Res<()> {
    extra(c)?;
    let n = c.be32()?;
    if u64::from(n) * 12 > c.avail() {
        return Err(Bad);
    }
    let mut entries = Vec::new();
    for _ in 0..n {
        let first_chunk = c.be32()?.wrapping_sub(1);
        let per_chunk = c.be32()?;
        c.be32()?;
        entries.push((first_chunk, per_chunk));
    }
    if n > 0 {
        for w in entries.windows(2) {
            if w[1].0 < w[0].0 || w[0].1 == 0 {
                return Err(Bad);
            }
        }
        if entries[entries.len() - 1].1 == 0 {
            return Err(Bad);
        }
    }
    Ok(())
}

fn elst<R: Read + Seek>(c: &mut Cur<'_, R>) -> Res<()> {
    let (version, _) = extra(c)?;
    let n = c.be32()?;
    if n == 0 {
        return Ok(());
    }
    match version {
        0 => table(c, n, 12),
        1 => table(c, n, 20),
        _ => Err(Bad),
    }
}

fn descriptor_header<R: Read + Seek>(c: &mut Cur<'_, R>) -> Res<(u8, u32)> {
    let tag = c.u8()?;
    let mut size = 0u32;
    for _ in 0..4 {
        let v = c.u8()?;
        size = (size << 7) | u32::from(v & 0x7f);
        if v & 0x80 == 0 {
            break;
        }
    }
    Ok((tag, size))
}

fn esds<R: Read + Seek>(c: &mut Cur<'_, R>, h: Hdr) -> Res<()> {
    extra(c)?;
    let mut found = false;
    c.scoped(h.data_len.wrapping_sub(EXTRA), |c| {
        while c.avail() > 2 {
            let (tag, size) = descriptor_header(c)?;
            if tag == 0x03 {
                es_descriptor(c, size)?;
                found = true;
            } else {
                c.skip(u64::from(size))?;
            }
        }
        Ok(())
    })?;
    if found { Ok(()) } else { Err(Bad) }
}

fn es_descriptor<R: Read + Seek>(c: &mut Cur<'_, R>, len: u32) -> Res<()> {
    c.be16()?;
    let flags = c.u8()?;
    if flags & 0x80 != 0 {
        c.le16()?;
    }
    if flags & 0x40 != 0 {
        let n = c.u8()?;
        c.skip(u64::from(n))?;
    }
    if flags & 0x20 != 0 {
        c.le16()?;
    }
    let (mut dec, mut sl) = (false, false);
    c.scoped(u64::from(len).wrapping_sub(3), |c| {
        while c.avail() > 2 {
            let (tag, size) = descriptor_header(c)?;
            match tag {
                0x04 => {
                    decoder_config(c, size)?;
                    dec = true;
                }
                0x06 => {
                    if c.u8()? != 2 {
                        return Err(Bad);
                    }
                    sl = true;
                }
                _ => c.skip(u64::from(size))?,
            }
        }
        Ok(())
    })?;
    if dec && sl { Ok(()) } else { Err(Bad) }
}

fn decoder_config<R: Read + Seek>(c: &mut Cur<'_, R>, len: u32) -> Res<()> {
    c.u8()?;
    c.u8()?;
    c.be24()?;
    c.be32()?;
    c.be32()?;
    c.scoped(u64::from(len).wrapping_sub(13), |c| {
        while c.avail() > 2 {
            let (_, size) = descriptor_header(c)?;
            c.skip(u64::from(size))?;
        }
        Ok(())
    })
}

fn pcm_bytes(kind: &[u8; 4]) -> Option<u32> {
    match kind {
        b"raw " => Some(1),
        b"sowt" | b"twos" => Some(2),
        b"in24" => Some(3),
        b"in32" | b"fl32" => Some(4),
        b"fl64" => Some(8),
        _ => None,
    }
}

fn lpcm_supported(bits: u32, flags: u32) -> bool {
    if flags & 1 != 0 {
        matches!(bits, 32 | 64)
    } else {
        matches!(bits, 8 | 16 | 24 | 32)
    }
}

fn audio_entry<R: Read + Seek>(c: &mut Cur<'_, R>, mut h: Hdr) -> Res<()> {
    let start = c.pos;
    c.skip(6)?;
    c.be16()?;
    let version = c.be16()?;
    c.skip(6)?;
    let channels = u32::from(c.be16()?);
    let sample_size = c.be16()?;
    c.skip(4)?;
    c.be32()?;
    let is_pcm = h.kind == *b"lpcm" || pcm_bytes(&h.kind).is_some();
    let mut have_codec = false;
    match version {
        0 | 1 => {
            if version == 1 {
                c.be32()?;
                let per_sample = c.be32()?;
                c.be32()?;
                c.be32()?;
                if is_pcm && pcm_bytes(&h.kind).ok_or(Bad)? != per_sample {
                    return Err(Bad);
                }
            } else if is_pcm && u32::from(sample_size) != 8 * pcm_bytes(&h.kind).ok_or(Bad)? {
                return Err(Bad);
            }
            if is_pcm {
                if !matches!(channels, 1 | 2) {
                    return Err(Bad);
                }
                have_codec = true;
            }
        }
        2 => {
            c.skip(4)?;
            c.be64()?;
            let channels = c.be32()?;
            if c.be32()? != 0x7f00_0000 {
                return Err(Bad);
            }
            let bits = c.be32()?;
            let flags = c.be32()?;
            c.be32()?;
            c.be32()?;
            if is_pcm && lpcm_supported(bits, flags) {
                if !(1..=26).contains(&channels) {
                    return Err(Bad);
                }
                have_codec = true;
            }
        }
        _ => return Err(Bad),
    }
    h.data_len = h.data_len.wrapping_sub(c.pos - start);
    let mut it = Iter::child(c, h);
    while let Some(e) = it.next(c)? {
        match &e.kind {
            b"esds" => {
                if h.kind != *b"mp4a" || have_codec {
                    return Err(Bad);
                }
                esds(c, e)?;
                have_codec = true;
            }
            b"alac" => {
                if h.kind != *b"alac" || have_codec {
                    return Err(Bad);
                }
                alac(c, e)?;
                have_codec = true;
            }
            b"dfLa" => {
                if h.kind != *b"fLaC" || have_codec {
                    return Err(Bad);
                }
                flac_config(c)?;
                have_codec = true;
            }
            b"dOps" => {
                if h.kind != *b"Opus" || have_codec {
                    return Err(Bad);
                }
                opus_config(c, e)?;
                have_codec = true;
            }
            b"wave" => {
                let mut wi = Iter::child(c, e);
                let mut wave_esds = false;
                while let Some(we) = wi.next(c)? {
                    if &we.kind == b"esds" {
                        esds(c, we)?;
                        wave_esds = true;
                    }
                }
                if wave_esds {
                    if have_codec {
                        return Err(Bad);
                    }
                    have_codec = true;
                }
            }
            _ => {}
        }
    }
    if h.kind == *b".mp3" && have_codec {
        Err(Bad)
    } else {
        Ok(())
    }
}

fn alac<R: Read + Seek>(c: &mut Cur<'_, R>, h: Hdr) -> Res<()> {
    let (version, flags) = extra(c)?;
    if version != 0 || flags != 0 || h.data_len <= EXTRA {
        return Err(Bad);
    }
    match h.data_len - EXTRA {
        24 | 48 => c.skip(h.data_len - EXTRA),
        _ => Err(Bad),
    }
}

fn flac_config<R: Read + Seek>(c: &mut Cur<'_, R>) -> Res<()> {
    let (version, flags) = extra(c)?;
    if version != 0 || flags != 0 {
        return Err(Bad);
    }
    let block = c.u8()?;
    let len = c.be24()?;
    if block & 0x7f != 0 || len != 34 {
        return Err(Bad);
    }
    crate::flac::stream_info_check(c)
}

fn opus_config<R: Read + Seek>(c: &mut Cur<'_, R>, h: Hdr) -> Res<()> {
    if !(11..=268).contains(&h.data_len) {
        return Err(Bad);
    }
    let first = c.u8()?;
    c.skip(h.data_len - 1)?;
    if first == 0 { Ok(()) } else { Err(Bad) }
}

fn stsd<R: Read + Seek>(c: &mut Cur<'_, R>) -> Res<()> {
    extra(c)?;
    if c.be32()? != 1 {
        return Err(Bad);
    }
    let h = header(c)?;
    let audio = matches!(
        &h.kind,
        b"mp4a"
            | b"alac"
            | b"fLaC"
            | b"Opus"
            | b".mp3"
            | b"lpcm"
            | b"wave"
            | b"alaw"
            | b"ulaw"
            | b"raw "
            | b"sowt"
            | b"twos"
            | b"in24"
            | b"in32"
            | b"fl32"
            | b"fl64"
    );
    if audio {
        audio_entry(c, h)?;
    }
    Ok(())
}

fn stbl<R: Read + Seek>(c: &mut Cur<'_, R>, h: Hdr) -> Res<()> {
    let mut it = Iter::child(c, h);
    let (mut sd, mut ts, mut sc, mut sz) = (false, false, false, false);
    while let Some(e) = it.next(c)? {
        match &e.kind {
            b"stsd" => {
                stsd(c)?;
                sd = true;
            }
            b"stts" => {
                extra(c)?;
                let n = c.be32()?;
                table(c, n, 8)?;
                ts = true;
            }
            b"stsc" => {
                stsc(c)?;
                sc = true;
            }
            b"stsz" => {
                extra(c)?;
                let size = c.be32()?;
                let count = c.be32()?;
                if size == 0 {
                    table(c, count, 4)?;
                }
                sz = true;
            }
            b"stco" | b"co64" => {
                extra(c)?;
                let n = c.be32()?;
                table(c, n, if &e.kind == b"stco" { 4 } else { 8 })?;
            }
            _ => {}
        }
    }
    if sd && ts && sc && sz { Ok(()) } else { Err(Bad) }
}

fn minf<R: Read + Seek>(c: &mut Cur<'_, R>, h: Hdr) -> Res<()> {
    let mut it = Iter::child(c, h);
    let mut have_stbl = false;
    while let Some(e) = it.next(c)? {
        match &e.kind {
            b"smhd" => {
                extra(c)?;
                c.be32()?;
            }
            b"stbl" => {
                stbl(c, e)?;
                have_stbl = true;
            }
            _ => {}
        }
    }
    if have_stbl { Ok(()) } else { Err(Bad) }
}

fn mdia<R: Read + Seek>(c: &mut Cur<'_, R>, h: Hdr) -> Res<u32> {
    let mut it = Iter::child(c, h);
    let (mut timescale, mut have_hdlr, mut have_minf) = (None, false, false);
    while let Some(e) = it.next(c)? {
        match &e.kind {
            b"mdhd" => timescale = Some(mdhd(c)?),
            b"hdlr" => {
                hdlr(c, e)?;
                have_hdlr = true;
            }
            b"minf" => {
                minf(c, e)?;
                have_minf = true;
            }
            _ => {}
        }
    }
    match (timescale, have_hdlr, have_minf) {
        (Some(t), true, true) => Ok(t),
        _ => Err(Bad),
    }
}

fn trak<R: Read + Seek>(c: &mut Cur<'_, R>, h: Hdr) -> Res<()> {
    let mut it = Iter::child(c, h);
    let (mut have_tkhd, mut timescale) = (false, None);
    while let Some(e) = it.next(c)? {
        match &e.kind {
            b"tkhd" => {
                tkhd(c)?;
                have_tkhd = true;
            }
            b"edts" => {
                let mut ei = Iter::child(c, e);
                while let Some(ee) = ei.next(c)? {
                    if &ee.kind == b"elst" {
                        elst(c)?;
                    }
                }
            }
            b"mdia" => timescale = Some(mdia(c, e)?),
            _ => {}
        }
    }
    match (have_tkhd, timescale) {
        (true, Some(t)) if t != 0 => Ok(()),
        _ => Err(Bad),
    }
}

fn data_value(data_type: u32, data: &[u8]) -> Option<(String, bool)> {
    let text = |s: String| Some((s, false));
    let number = |v: i128| Some((v.to_string(), true));
    match (data_type, data.len()) {
        (0, _) => {
            let end = data.iter().position(|b| *b == 0).unwrap_or(data.len());
            text(String::from_utf8_lossy(&data[..end]).into_owned())
        }
        (1 | 4, _) => text(String::from_utf8_lossy(data).into_owned()),
        (2 | 5, _) => text(text::decode(data, Fallback::Utf16Be)),
        (3, _) => text(text::decode(data, Fallback::ShiftJis)),
        (75 | 22, 1) => number(i128::from(data[0])),
        (76 | 22, 2) => number(i128::from(u16::from_be_bytes([data[0], data[1]]))),
        (77 | 22, 4) => number(i128::from(u32::from_be_bytes([data[0], data[1], data[2], data[3]]))),
        (78, 8) => number(i128::from(u64::from_be_bytes(data.try_into().ok()?))),
        (65 | 21, 1) => number(i128::from(data[0] as i8)),
        (66 | 21, 2) => number(i128::from(i16::from_be_bytes([data[0], data[1]]))),
        (67 | 21, 4) => number(i128::from(i32::from_be_bytes([data[0], data[1], data[2], data[3]]))),
        (74, 8) => number(i128::from(i64::from_be_bytes(data.try_into().ok()?))),
        _ => None,
    }
}

struct DataAtom {
    data_type: u32,
    data: Vec<u8>,
}

fn data_atom<R: Read + Seek>(c: &mut Cur<'_, R>, h: Hdr) -> Res<DataAtom> {
    let (version, flags) = extra(c)?;
    if version != 0 {
        return Err(Bad);
    }
    c.be32()?;
    let data = c.bytes(h.data_len.wrapping_sub(EXTRA + 4))?;
    Ok(DataAtom { data_type: flags, data })
}

fn namespace<R: Read + Seek>(c: &mut Cur<'_, R>, h: Hdr) -> Res<String> {
    extra(c)?;
    Ok(String::from_utf8_lossy(&c.bytes(h.data_len.wrapping_sub(EXTRA))?).into_owned())
}

struct MetaTag {
    values: Vec<DataAtom>,
    mean: Option<String>,
    name: Option<String>,
}

impl MetaTag {
    fn full_name(&self) -> String {
        if self.mean.is_none() && self.name.is_none() {
            return String::new();
        }
        format!(
            "{}:{}",
            self.mean.as_deref().unwrap_or(""),
            self.name.as_deref().unwrap_or("")
        )
    }

    fn push(&self, field: Field, out: &mut Vec<Tag>) {
        for v in &self.values {
            if let Some((value, numeric)) = data_value(v.data_type, &v.data) {
                crate::keep(out, Tag { field, value, numeric });
            }
        }
    }
}

fn meta_tag<R: Read + Seek>(c: &mut Cur<'_, R>, h: Hdr) -> Res<MetaTag> {
    let mut it = Iter::child(c, h);
    let mut tag = MetaTag {
        values: Vec::new(),
        mean: None,
        name: None,
    };
    while let Some(e) = it.next(c)? {
        match &e.kind {
            b"data" => tag.values.push(data_atom(c, e)?),
            b"name" => tag.name = Some(namespace(c, e)?),
            b"mean" => tag.mean = Some(namespace(c, e)?),
            _ => {}
        }
    }
    Ok(tag)
}

fn ilst<R: Read + Seek>(c: &mut Cur<'_, R>, h: Hdr) -> Res<Vec<Tag>> {
    let mut it = Iter::child(c, h);
    let mut tags = Vec::new();
    while let Some(e) = it.next(c)? {
        match &e.kind {
            b"rtng" | b"\xa9art" | b"pgap" | b"hdvd" => {}
            b"\xa9ART" => meta_tag(c, e)?.push(Field::Artist, &mut tags),
            b"aART" => meta_tag(c, e)?.push(Field::AlbumArtist, &mut tags),
            b"\xa9alb" => meta_tag(c, e)?.push(Field::Album, &mut tags),
            b"\xa9nam" => meta_tag(c, e)?.push(Field::Title, &mut tags),
            b"----" => {
                let tag = meta_tag(c, e)?;
                if tag.full_name() == "com.apple.iTunes:ARTISTS" {
                    tag.push(Field::Artist, &mut tags);
                }
            }
            b"gnre" => {
                let tag = meta_tag(c, e)?;
                if tag.values.first().is_some_and(|v| v.data.len() < 2) {
                    return Err(Bad);
                }
            }
            b"catg" | b"\xa9cmt" | b"cpil" | b"\xa9wrt" | b"cprt" | b"covr" | b"\xa9gen" | b"\xa9day" | b"desc"
            | b"disk" | b"\xa9enc" | b"\xa9too" | b"\xa9grp" | b"egid" | b"keyw" | b"ldes" | b"\xa9lyr" | b"stik"
            | b"ownr" | b"pcst" | b"purd" | b"rate" | b"soaa" | b"soal" | b"soar" | b"soco" | b"sonm" | b"tmpo"
            | b"trkn" | b"tven" | b"tves" | b"tvnn" | b"tvsn" | b"tvsh" | b"purl" => {
                meta_tag(c, e)?;
            }
            _ => {}
        }
    }
    Ok(tags)
}

/// A `meta` atom's tags (from its last `ilst`), or none when it has no `ilst`.
fn meta<R: Read + Seek>(c: &mut Cur<'_, R>, mut h: Hdr) -> Res<Option<Vec<Tag>>> {
    extra(c)?;
    h.data_len = h.data_len.wrapping_sub(EXTRA);
    let mut it = Iter::child(c, h);
    let mut tags = None;
    while let Some(e) = it.next(c)? {
        if &e.kind == b"ilst" {
            tags = Some(ilst(c, e)?);
        }
    }
    Ok(tags)
}

struct Moov {
    meta: Option<Vec<Tag>>,
    traks: usize,
    trexs: Option<usize>,
}

fn mvex<R: Read + Seek>(c: &mut Cur<'_, R>, h: Hdr) -> Res<usize> {
    let mut it = Iter::child(c, h);
    let mut trexs = 0usize;
    while let Some(e) = it.next(c)? {
        match &e.kind {
            b"mehd" => match extra(c)?.0 {
                0 => {
                    c.be32()?;
                }
                1 => {
                    c.be64()?;
                }
                _ => return Err(Bad),
            },
            b"trex" => {
                extra(c)?;
                c.skip(20)?;
                trexs += 1;
            }
            _ => {}
        }
    }
    Ok(trexs)
}

fn moov<R: Read + Seek>(c: &mut Cur<'_, R>, h: Hdr) -> Res<Moov> {
    let mut it = Iter::child(c, h);
    let (mut have_mvhd, mut traks, mut trexs, mut udta) = (false, 0usize, None, None);
    while let Some(e) = it.next(c)? {
        match &e.kind {
            b"mvhd" => {
                mvhd(c)?;
                have_mvhd = true;
            }
            b"trak" => {
                trak(c, e)?;
                traks += 1;
            }
            b"mvex" => trexs = Some(mvex(c, e)?),
            b"udta" => {
                let mut ui = Iter::child(c, e);
                let mut last = None;
                while let Some(ue) = ui.next(c)? {
                    if &ue.kind == b"meta" {
                        last = meta(c, ue)?;
                    }
                }
                udta = Some(last);
            }
            _ => {}
        }
    }
    if !have_mvhd {
        return Err(Bad);
    }
    Ok(Moov {
        meta: udta.flatten(),
        traks,
        trexs,
    })
}

fn sidx<R: Read + Seek>(c: &mut Cur<'_, R>) -> Res<()> {
    let (version, _) = extra(c)?;
    c.skip(8)?;
    match version {
        0 => c.skip(8)?,
        1 => c.skip(16)?,
        _ => return Err(Bad),
    }
    c.be16()?;
    let n = c.be16()?;
    table(c, u32::from(n), 12)
}

/// `at` is the offset of the `ftyp` marker, four bytes into the first atom.
pub(crate) fn read<R: Read + Seek>(inp: &mut Input<R>, at: u64) -> Res<Vec<Tag>> {
    let total = inp.len();
    let mut c = Cur::new(inp, at.saturating_sub(4));
    let mut it = Iter::root(&c, total);
    let (mut ftyp_seen, mut moov_atom) = (false, None);
    let mut revisions: Vec<Option<Vec<Tag>>> = Vec::new();
    while let Some(h) = it.next(&mut c)? {
        match &h.kind {
            b"ftyp" => {
                if h.data_len < 8 || h.data_len & 3 != 0 {
                    return Err(Bad);
                }
                c.skip(h.data_len)?;
                ftyp_seen = true;
            }
            b"moov" => moov_atom = Some(moov(&mut c, h)?),
            b"sidx" => sidx(&mut c)?,
            b"meta" => revisions.push(meta(&mut c, h)?),
            _ => {}
        }
    }
    if !ftyp_seen {
        return Err(Bad);
    }
    let moov_atom = moov_atom.ok_or(Bad)?;
    c.pos = 0;
    let mut it = Iter::root(&c, total);
    while let Some(h) = it.next(&mut c)? {
        if matches!(&h.kind, b"mdat" | b"moof") {
            break;
        }
    }
    revisions.push(moov_atom.meta);
    if moov_atom.trexs.is_some_and(|n| n != moov_atom.traks) {
        return Err(Bad);
    }
    Ok(revisions.into_iter().flatten().next().unwrap_or_default())
}
