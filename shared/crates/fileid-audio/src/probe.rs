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

fn markers() -> Vec<(Kind, Vec<&'static [u8]>)> {
    let mpa: Vec<&'static [u8]> = MPA_MARKERS.iter().map(|m| m.as_slice()).collect();
    vec![
        (Kind::Adts, vec![&[0xff, 0xf1]]),
        (Kind::Caf, vec![b"caff"]),
        (Kind::Flac, vec![b"fLaC"]),
        (Kind::Mp4, vec![b"ftyp"]),
        (Kind::Mpa, mpa),
        (Kind::Aiff, vec![b"FORM"]),
        (Kind::Wave, vec![b"RIFF"]),
        (Kind::Ogg, vec![b"OggS"]),
        (Kind::Mkv, vec![b"\x1a\x45\xdf\xa3"]),
        (Kind::Id3, vec![b"ID3"]),
    ]
}

fn fnv1a(key: [u8; 2]) -> u32 {
    key.iter()
        .fold(0x811c_9dc5u32, |s, b| (s ^ u32::from(*b)).wrapping_mul(0x0100_0193))
}

fn bloom_indices(key: [u8; 2]) -> [usize; 3] {
    let hash = fnv1a(key);
    let h0 = (hash >> 16) as u16;
    let h1 = hash as u16;
    let m = FILTER_BITS - 1;
    [
        usize::from(h0) & m,
        usize::from(h0.wrapping_add(h1)) & m,
        usize::from(h0.wrapping_add(h1.wrapping_mul(2))) & m,
    ]
}

struct Filter {
    bits: Vec<u64>,
}

impl Filter {
    fn new(table: &[(Kind, Vec<&'static [u8]>)]) -> Self {
        let mut bits = vec![0u64; FILTER_BITS >> 6];
        for (_, ms) in table {
            for m in ms {
                for i in bloom_indices([m[0], m[1]]) {
                    bits[i >> 6] |= 1 << (i & 63);
                }
            }
        }
        Self { bits }
    }

    fn may_contain(&self, key: [u8; 2]) -> bool {
        bloom_indices(key)
            .iter()
            .all(|i| self.bits[i >> 6] & (1 << (i & 63)) != 0)
    }
}

/// The next marker at or after `from`: its offset and kind, or `Err` when the scan fails.
fn next_marker<R: Read + Seek>(
    inp: &mut Input<R>,
    from: u64,
    filter: &Filter,
    table: &[(Kind, Vec<&'static [u8]>)],
) -> Res<(u64, Kind)> {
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
        if filter.may_contain(win.to_be_bytes()) {
            let mut context = [0u8; 16];
            context[..2].copy_from_slice(&win.to_be_bytes());
            inp.fill(from + count, &mut context[2..]).ok_or(crate::Bad)?;
            for (kind, ms) in table {
                for m in ms {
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
    let table = markers();
    let filter = Filter::new(&table);
    let mut pos = 0u64;
    let mut leading: Option<Vec<Tag>> = None;
    loop {
        let (at, kind) = next_marker(inp, pos, &filter, &table)?;
        if kind == Kind::Id3 {
            let (tags, end) = id3v2::read(inp, at)?;
            if leading.is_none() {
                leading = Some(tags);
            }
            pos = end;
            continue;
        }
        let mut out = leading.unwrap_or_default();
        out.extend(run_format(inp, kind, at)?);
        if matches!(kind, Kind::Mpa | Kind::Adts) {
            id3v1::fill_missing(inp, &mut out);
        }
        return Ok(out);
    }
}
