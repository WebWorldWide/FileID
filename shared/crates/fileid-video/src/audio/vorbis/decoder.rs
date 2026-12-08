//! Audio packet decoding: floors, residues, channel decoupling, inverse MDCT and windowed overlap-add.

use super::bitreader::{BitReader, ilog};
use super::mdct::Mdct;
use super::setup::{Identification, Setup};
use crate::{Error, Result};

pub struct Decoder {
    ident: Identification,
    setup: Setup,
    mdct: [Mdct; 2],
    slopes: [Vec<f32>; 2],
    tails: Option<Tails>,
    floors: Vec<Vec<f32>>,
    spectra: Vec<Vec<f32>>,
    window: Vec<f32>,
    block: Vec<f32>,
}

struct Tails {
    size: usize,
    channels: Vec<Vec<f32>>,
}

fn slope(len: usize) -> Vec<f32> {
    (0..len)
        .map(|i| {
            let x = (i as f64 + 0.5) / len as f64 * std::f64::consts::FRAC_PI_2;
            (std::f64::consts::FRAC_PI_2 * x.sin().powi(2)).sin() as f32
        })
        .collect()
}

impl Decoder {
    pub(super) fn new(ident: Identification, setup: Setup) -> Self {
        let [small, large] = ident.block_sizes;
        Self {
            ident,
            setup,
            mdct: [Mdct::new(small), Mdct::new(large)],
            slopes: [slope(small / 2), slope(large / 2)],
            tails: None,
            floors: vec![Vec::new(); ident.channels],
            spectra: vec![Vec::new(); ident.channels],
            window: Vec::new(),
            block: vec![0.0; large],
        }
    }

    pub fn channels(&self) -> usize {
        self.ident.channels
    }

    pub fn sample_rate(&self) -> u32 {
        self.ident.sample_rate
    }

    /// Forgets the previous block, as after a seek: the next packet produces no samples.
    pub fn reset(&mut self) {
        self.tails = None;
    }

    fn build_window(&mut self, flag: usize, previous_long: bool, next_long: bool) {
        let size = self.ident.block_sizes[flag];
        let small = self.ident.block_sizes[0];
        let half = size / 2;
        self.window.clear();
        self.window.resize(size, 0.0);
        let (left_start, left) = if flag == 1 && !previous_long {
            (size / 4 - small / 4, &self.slopes[0])
        } else {
            (0, &self.slopes[flag])
        };
        let (right_start, right) = if flag == 1 && !next_long {
            (size * 3 / 4 - small / 4, &self.slopes[0])
        } else {
            (half, &self.slopes[flag])
        };
        self.window[left_start..left_start + left.len()].copy_from_slice(left);
        self.window[left_start + left.len()..right_start].fill(1.0);
        for (i, slot) in self.window[right_start..right_start + right.len()]
            .iter_mut()
            .enumerate()
        {
            *slot = right[right.len() - 1 - i];
        }
    }

    /// Decodes one audio packet, appending the finished samples of every channel to `out`. The first packet after
    /// creation or `reset` produces none. Returns the number of samples appended per channel.
    pub fn decode_packet(&mut self, packet: &[u8], out: &mut [Vec<f32>]) -> Result<usize> {
        let channels = self.ident.channels;
        if out.len() != channels {
            return Err(Error::Malformed("output channel count"));
        }
        let mut r = BitReader::new(packet);
        if r.take(1)? != 0 {
            return Err(Error::Malformed("vorbis packet is not audio"));
        }
        let mode_index = r.take(ilog(self.setup.modes.len() as u32 - 1))? as usize;
        let mode = self
            .setup
            .modes
            .get(mode_index)
            .ok_or(Error::Malformed("vorbis mode number"))?;
        let flag = usize::from(mode.long);
        let (previous_long, next_long) = if mode.long {
            (r.take_flag()?, r.take_flag()?)
        } else {
            (true, true)
        };
        let size = self.ident.block_sizes[flag];
        let half = size / 2;
        let mapping = &self.setup.mappings[mode.mapping];

        let mut used = vec![false; channels];
        for ch in 0..channels {
            let floor = &self.setup.floors[mapping.submaps[mapping.mux[ch]].floor];
            self.floors[ch].resize(half, 0.0);
            used[ch] = floor.decode(&self.setup.books, &mut r, flag, &mut self.floors[ch]);
            self.spectra[ch].clear();
            self.spectra[ch].resize(half, 0.0);
        }
        let mut decode_flags = used.clone();
        for &(magnitude, angle) in &mapping.couplings {
            if decode_flags[magnitude] || decode_flags[angle] {
                decode_flags[magnitude] = true;
                decode_flags[angle] = true;
            }
        }

        for (index, submap) in mapping.submaps.iter().enumerate() {
            let members: Vec<usize> = (0..channels)
                .filter(|&ch| mapping.mux[ch] == index)
                .collect();
            let skip: Vec<bool> = members.iter().map(|&ch| !decode_flags[ch]).collect();
            let mut work: Vec<Vec<f32>> = members
                .iter()
                .map(|&ch| std::mem::take(&mut self.spectra[ch]))
                .collect();
            self.setup.residues[submap.residue].decode(
                &self.setup.books,
                &mut r,
                half,
                &mut work,
                &skip,
            );
            for (&ch, vector) in members.iter().zip(work) {
                self.spectra[ch] = vector;
            }
        }

        for &(magnitude, angle) in mapping.couplings.iter().rev() {
            let (m, a) = pair(&mut self.spectra, magnitude, angle);
            for (m, a) in m.iter_mut().zip(a.iter_mut()) {
                let (mag, ang) = (*m, *a);
                (*m, *a) = if mag > 0.0 {
                    if ang > 0.0 {
                        (mag, mag - ang)
                    } else {
                        (mag + ang, mag)
                    }
                } else if ang > 0.0 {
                    (mag, mag + ang)
                } else {
                    (mag - ang, mag)
                };
            }
        }

        self.build_window(flag, previous_long, next_long);
        let mut tails = Vec::with_capacity(channels);
        let produced = self.tails.as_ref().map(|t| t.size / 4 + size / 4);
        for ch in 0..channels {
            if used[ch] {
                for (value, floor) in self.spectra[ch].iter_mut().zip(&self.floors[ch]) {
                    *value *= floor;
                }
                self.mdct[flag].inverse(&self.spectra[ch], &mut self.block[..size]);
                for (sample, weight) in self.block[..size].iter_mut().zip(&self.window) {
                    *sample *= weight;
                }
            } else {
                self.block[..size].fill(0.0);
            }
            if let (Some(previous), Some(count)) = (&self.tails, produced) {
                let tail = &previous.channels[ch];
                let start = count as isize - half as isize;
                out[ch].extend((0..count).map(|p| {
                    let old = tail.get(p).copied().unwrap_or(0.0);
                    let new = usize::try_from(p as isize - start).map_or(0.0, |q| self.block[q]);
                    old + new
                }));
            }
            tails.push(self.block[half..size].to_vec());
        }
        self.tails = Some(Tails {
            size,
            channels: tails,
        });
        Ok(produced.unwrap_or(0))
    }
}

fn pair(spectra: &mut [Vec<f32>], first: usize, second: usize) -> (&mut Vec<f32>, &mut Vec<f32>) {
    if first < second {
        let (low, high) = spectra.split_at_mut(second);
        (&mut low[first], &mut high[0])
    } else {
        let (low, high) = spectra.split_at_mut(first);
        (&mut high[0], &mut low[second])
    }
}
