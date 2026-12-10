use std::io::{Read, Seek};

use crate::input::Input;
use crate::{Res, Tag, adts, caf, flac, id3v1, id3v2, mkv, mp4, mpa, ogg, riff};

const SEARCH_LIMIT: u64 = 1024 * 1024;
const FILTER_BITS: usize = 2 * 1024 * 8;

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Adts,
    Caf,
    Flac,
    Mp4,
    Mpa,
    Aiff,
    Wave,
    Ogg,
    Mkv,
    Id3,
}

const MPA_MARKERS: [[u8; 2]; 18] = [
    [0xff, 0xfe],
    [0xff, 0xff],
    [0xff, 0xf6],
    [0xff, 0xf7],
    [0xff, 0xe6],
    [0xff, 0xe7],
    [0xff, 0xfc],
    [0xff, 0xfd],
    [0xff, 0xf4],
    [0xff, 0xf5],
    [0xff, 0xe4],
    [0xff, 0xe5],
    [0xff, 0xfa],
    [0xff, 0xfb],
    [0xff, 0xf2],
    [0xff, 0xf3],
    [0xff, 0xe2],
    [0xff, 0xe3],
];

type Table = [(Kind, &'static [&'static [u8]])];

const MPA: [&[u8]; 18] = {
    let mut out: [&[u8]; 18] = [&[]; 18];
    let mut i = 0;
    while i < MPA_MARKERS.len() {
        out[i] = &MPA_MARKERS[i];
        i += 1;
    }
    out
};

static MARKERS: [(Kind, &[&[u8]]); 10] = [
    (Kind::Adts, &[&[0xff, 0xf1]]),
    (Kind::Caf, &[b"caff"]),
    (Kind::Flac, &[b"fLaC"]),
    (Kind::Mp4, &[b"ftyp"]),
    (Kind::Mpa, &MPA),
    (Kind::Aiff, &[b"FORM"]),
    (Kind::Wave, &[b"RIFF"]),
    (Kind::Ogg, &[b"OggS"]),
    (Kind::Mkv, &[b"\x1a\x45\xdf\xa3"]),
    (Kind::Id3, &[b"ID3"]),
];

const fn fnv1a(key: [u8; 2]) -> u32 {
    let mut s = 0x811c_9dc5u32;
    let mut i = 0;
    while i < 2 {
        s = (s ^ key[i] as u32).wrapping_mul(0x0100_0193);
        i += 1;
    }
    s
}

const fn bloom_indices(key: [u8; 2]) -> [usize; 3] {
    let hash = fnv1a(key);
    let h0 = (hash >> 16) as u16;
    let h1 = hash as u16;
    let m = FILTER_BITS - 1;
    [
        h0 as usize & m,
        h0.wrapping_add(h1) as usize & m,
        h0.wrapping_add(h1.wrapping_mul(2)) as usize & m,
    ]
}

static FILTER: [u64; FILTER_BITS >> 6] = {
    let mut bits = [0u64; FILTER_BITS >> 6];
    let mut t = 0;
    while t < MARKERS.len() {
        let ms = MARKERS[t].1;
        let mut m = 0;
        while m < ms.len() {
            let idx = bloom_indices([ms[m][0], ms[m][1]]);
            let mut k = 0;
            while k < 3 {
                bits[idx[k] >> 6] |= 1 << (idx[k] & 63);
                k += 1;
            }
            m += 1;
        }
        t += 1;
    }
    bits
};

fn may_contain(key: [u8; 2]) -> bool {
    bloom_indices(key)
        .iter()
        .all(|i| FILTER[i >> 6] & (1 << (i & 63)) != 0)
}

/// The next marker at or after `from`: its offset and kind, or `Err` when the scan fails.
fn next_marker<R: Read + Seek>(inp: &mut Input<R>, from: u64, table: &Table) -> Res<(u64, Kind)> {
    let mut win = 0u16;
    let mut count = 0u64;
    loop {
        let Some(byte) = inp.byte(from + count) else {
            return Err(crate::Bad);
        };
        win = (win << 8) | u16::from(byte);
        count += 1;
        if count > SEARCH_LIMIT {
            return Err(crate::Bad);
        }
        if may_contain(win.to_be_bytes()) {
            let mut context = [0u8; 16];
            context[..2].copy_from_slice(&win.to_be_bytes());
            inp.fill(from + count, &mut context[2..]).ok_or(crate::Bad)?;
            for (kind, ms) in table {
                for m in *ms {
                    if context[..m.len()] == **m {
                        return Ok(((from + count).saturating_sub(2), *kind));
                    }
                }
            }
        }
    }
}

fn run_format<R: Read + Seek>(inp: &mut Input<R>, kind: Kind, at: u64) -> Res<Vec<Tag>> {
    match kind {
        Kind::Adts => adts::read(inp, at),
        Kind::Caf => caf::read(inp, at),
        Kind::Flac => flac::read(inp, at),
        Kind::Mp4 => mp4::read(inp, at),
        Kind::Mpa => mpa::read(inp, at),
        Kind::Aiff => riff::read_aiff(inp, at),
        Kind::Wave => riff::read_wave(inp, at),
        Kind::Ogg => ogg::read(inp, at),
        Kind::Mkv => mkv::read(inp, at),
        Kind::Id3 => unreachable!(),
    }
}

pub(crate) fn probe<R: Read + Seek>(inp: &mut Input<R>) -> Res<Vec<Tag>> {
    let mut pos = 0u64;
    let mut leading: Option<Vec<Tag>> = None;
    loop {
        let (at, kind) = next_marker(inp, pos, &MARKERS)?;
        if kind == Kind::Id3 {
            let (tags, end) = id3v2::read(inp, at)?;
            if leading.is_none() {
                leading = Some(tags);
            }
            pos = end;
            continue;
        }
        let found = run_format(inp, kind, at)?;
        let mut out = match leading {
            Some(mut leading) if !leading.is_empty() => {
                leading.extend(found);
                leading
            }
            _ => found,
        };
        if matches!(kind, Kind::Mpa | Kind::Adts) {
            id3v1::fill_missing(inp, &mut out);
        }
        return Ok(out);
    }
}
