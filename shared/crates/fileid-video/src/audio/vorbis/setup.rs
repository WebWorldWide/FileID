//! The three header packets: identification, comment (skipped) and setup.

use super::bitreader::{BitReader, ilog};
use super::codebook::{Budget, Codebook};
use super::floor::Floor;
use super::residue::Residue;
use crate::{Error, Result};

pub(super) const MAX_CHANNELS: usize = 32;

#[derive(Clone, Copy, Debug)]
pub struct Identification {
    pub channels: usize,
    pub sample_rate: u32,
    pub block_sizes: [usize; 2],
}

pub(super) struct Submap {
    pub floor: usize,
    pub residue: usize,
}

pub(super) struct Mapping {
    pub couplings: Vec<(usize, usize)>,
    pub mux: Vec<usize>,
    pub submaps: Vec<Submap>,
}

pub(super) struct Mode {
    pub long: bool,
    pub mapping: usize,
}

pub(super) struct Setup {
    pub books: Vec<Codebook>,
    pub floors: Vec<Floor>,
    pub residues: Vec<Residue>,
    pub mappings: Vec<Mapping>,
    pub modes: Vec<Mode>,
}

fn header<'a>(packet: &'a [u8], kind: u8) -> Result<BitReader<'a>> {
    if packet.len() < 7 || packet[0] != kind || &packet[1..7] != b"vorbis" {
        return Err(Error::Malformed("vorbis header packet"));
    }
    let mut r = BitReader::new(packet);
    r.skip(56);
    Ok(r)
}

pub fn parse_identification(packet: &[u8]) -> Result<Identification> {
    let mut r = header(packet, 1)?;
    if r.take(32)? != 0 {
        return Err(Error::Malformed("vorbis version"));
    }
    let channels = r.take(8)? as usize;
    let sample_rate = r.take(32)?;
    for _ in 0..3 {
        r.take(32)?;
    }
    let small = r.take(4)?;
    let large = r.take(4)?;
    if !r.take_flag()? {
        return Err(Error::Malformed("vorbis identification framing"));
    }
    if channels == 0 || channels > MAX_CHANNELS || sample_rate == 0 {
        return Err(Error::Malformed("vorbis channels or sample rate"));
    }
    if !(6..=13).contains(&small) || !(6..=13).contains(&large) || small > large {
        return Err(Error::Malformed("vorbis block sizes"));
    }
    Ok(Identification {
        channels,
        sample_rate,
        block_sizes: [1 << small, 1 << large],
    })
}

pub fn check_comment(packet: &[u8]) -> Result<()> {
    header(packet, 3).map(|_| ())
}

fn parse_mapping(
    r: &mut BitReader,
    channels: usize,
    floors: usize,
    residues: usize,
) -> Result<Mapping> {
    if r.take(16)? != 0 {
        return Err(Error::Malformed("vorbis mapping type"));
    }
    let submap_count = if r.take_flag()? {
        r.take(4)? as usize + 1
    } else {
        1
    };
    let mut couplings = Vec::new();
    if r.take_flag()? {
        let bits = ilog(channels as u32 - 1);
        for _ in 0..r.take(8)? + 1 {
            let magnitude = r.take(bits)? as usize;
            let angle = r.take(bits)? as usize;
            if magnitude == angle || magnitude >= channels || angle >= channels {
                return Err(Error::Malformed("vorbis channel coupling"));
            }
            couplings.push((magnitude, angle));
        }
    }
    if r.take(2)? != 0 {
        return Err(Error::Malformed("vorbis mapping reserved bits"));
    }
    let mut mux = vec![0; channels];
    if submap_count > 1 {
        for slot in &mut mux {
            *slot = r.take(4)? as usize;
            if *slot >= submap_count {
                return Err(Error::Malformed("vorbis channel multiplex"));
            }
        }
    }
    let mut submaps = Vec::with_capacity(submap_count);
    for _ in 0..submap_count {
        r.take(8)?;
        let floor = r.take(8)? as usize;
        let residue = r.take(8)? as usize;
        if floor >= floors || residue >= residues {
            return Err(Error::Malformed("vorbis submap references"));
        }
        submaps.push(Submap { floor, residue });
    }
    Ok(Mapping {
        couplings,
        mux,
        submaps,
    })
}

pub fn parse_setup(packet: &[u8], ident: &Identification) -> Result<Setup> {
    let mut r = header(packet, 5)?;
    let mut budget = Budget::new();
    let count = r.take(8)? + 1;
    let books = (0..count)
        .map(|_| Codebook::parse(&mut r, &mut budget))
        .collect::<Result<Vec<_>>>()?;
    for _ in 0..r.take(6)? + 1 {
        if r.take(16)? != 0 {
            return Err(Error::Malformed("vorbis time domain transform"));
        }
    }
    let floors = (0..r.take(6)? + 1)
        .map(|_| Floor::parse(&mut r, &books, ident.block_sizes))
        .collect::<Result<Vec<_>>>()?;
    let residues = (0..r.take(6)? + 1)
        .map(|_| Residue::parse(&mut r, &books))
        .collect::<Result<Vec<_>>>()?;
    let mappings = (0..r.take(6)? + 1)
        .map(|_| parse_mapping(&mut r, ident.channels, floors.len(), residues.len()))
        .collect::<Result<Vec<_>>>()?;
    let mut modes = Vec::new();
    for _ in 0..r.take(6)? + 1 {
        let long = r.take_flag()?;
        let window = r.take(16)?;
        let transform = r.take(16)?;
        let mapping = r.take(8)? as usize;
        if window != 0 || transform != 0 || mapping >= mappings.len() {
            return Err(Error::Malformed("vorbis mode"));
        }
        modes.push(Mode { long, mapping });
    }
    if !r.take_flag()? {
        return Err(Error::Malformed("vorbis setup framing"));
    }
    Ok(Setup {
        books,
        floors,
        residues,
        mappings,
        modes,
    })
}
