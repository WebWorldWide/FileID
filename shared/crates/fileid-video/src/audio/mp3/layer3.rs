//! Layer III: side information, scale factors, Huffman decoding, requantisation, stereo, and the hybrid filter bank.

use super::bitstream::Bits;
use super::header::{Header, Mode};
use super::huffman;
use super::synth::{Synth, constants};
use super::tables::{SFB_LONG_WIDTHS, SFB_SHORT_WIDTHS};
use crate::{Error, Result};

const SLEN: [(u32, u32); 16] = [
    (0, 0),
    (0, 1),
    (0, 2),
    (0, 3),
    (3, 0),
    (1, 1),
    (1, 2),
    (1, 3),
    (2, 1),
    (2, 2),
    (2, 3),
    (3, 1),
    (3, 2),
    (3, 3),
    (4, 2),
    (4, 3),
];

/// Scale factors per partition for MPEG-2: three normal sets, then three for the intensity-stereo right channel.
/// Indexed by set, then long, short or mixed blocks.
const LSF_PARTITIONS: [[[usize; 4]; 3]; 6] = [
    [[6, 5, 5, 5], [9, 9, 9, 9], [6, 9, 9, 9]],
    [[6, 5, 7, 3], [9, 9, 12, 6], [6, 9, 12, 6]],
    [[11, 10, 0, 0], [18, 18, 0, 0], [15, 18, 0, 0]],
    [[7, 7, 7, 0], [12, 12, 12, 0], [6, 15, 12, 0]],
    [[6, 6, 6, 3], [12, 9, 9, 6], [6, 12, 9, 6]],
    [[8, 8, 5, 0], [15, 12, 9, 0], [6, 18, 9, 0]],
];

const PRETAB: [u8; 22] = [
    0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 1, 1, 2, 2, 3, 3, 3, 2, 0,
];

#[derive(Clone, Copy, Default)]
struct Granule {
    part23_bits: usize,
    big_values: usize,
    global_gain: i32,
    scalefac_compress: u32,
    switching: bool,
    block_type: u8,
    mixed: bool,
    table_select: [u8; 3],
    subblock_gain: [u8; 3],
    region0_count: usize,
    region1_count: usize,
    preflag: bool,
    scale_shift: u32,
    count1_table: u8,
    sf: Sf,
}

#[derive(Clone, Copy)]
struct Sf([u8; 40]);

impl Default for Sf {
    fn default() -> Self {
        Self([0; 40])
    }
}

impl Granule {
    fn is_short(&self) -> bool {
        self.block_type == 2
    }

    /// Long bands and first short band of a block: all long, all short, or mixed (long up to line 36; 8 kHz keeps
    /// the six long bands that other decoders use there, which the standard leaves open).
    fn band_split(&self, rate: usize) -> (usize, usize) {
        match (self.is_short(), self.mixed) {
            (false, _) => (22, 13),
            (true, false) => (0, 0),
            (true, true) if rate == 8 => (6, 3),
            (true, true) => {
                let widths = &SFB_LONG_WIDTHS[rate * 22..rate * 22 + 22];
                let (mut lines, mut bands) = (0, 0);
                while lines < 36 && bands < 22 {
                    lines += usize::from(widths[bands]);
                    bands += 1;
                }
                (bands, 3)
            }
        }
    }
}

struct SideInfo {
    main_data_begin: usize,
    scfsi: [[bool; 4]; 2],
    granules: [[Granule; 2]; 2],
}

fn parse_side_info(h: &Header, data: &[u8]) -> Result<SideInfo> {
    let mut bits = Bits::new(data);
    let channels = h.channels();
    let lsf = h.is_lsf();
    let mut info = SideInfo {
        main_data_begin: 0,
        scfsi: [[false; 4]; 2],
        granules: [[Granule::default(); 2]; 2],
    };
    info.main_data_begin = bits.get(if lsf { 8 } else { 9 }) as usize;
    bits.skip(match (lsf, channels) {
        (false, 1) => 5,
        (false, _) => 3,
        (true, 1) => 1,
        (true, _) => 2,
    });
    if !lsf {
        for ch in 0..channels {
            for band in 0..4 {
                info.scfsi[ch][band] = bits.bit();
            }
        }
    }
    for gr in 0..if lsf { 1 } else { 2 } {
        for ch in 0..channels {
            let mut g = Granule {
                part23_bits: bits.get(12) as usize,
                big_values: bits.get(9) as usize,
                global_gain: bits.get(8) as i32,
                scalefac_compress: bits.get(if lsf { 9 } else { 4 }),
                switching: bits.bit(),
                ..Granule::default()
            };
            if g.big_values > 288 {
                return Err(Error::Malformed("mp3 big_values"));
            }
            if g.switching {
                g.block_type = bits.get(2) as u8;
                if g.block_type == 0 {
                    return Err(Error::Malformed("mp3 block type"));
                }
                g.mixed = bits.bit();
                for t in &mut g.table_select[..2] {
                    *t = bits.get(5) as u8;
                }
                for s in &mut g.subblock_gain {
                    *s = bits.get(3) as u8;
                }
            } else {
                for t in &mut g.table_select {
                    *t = bits.get(5) as u8;
                }
                g.region0_count = bits.get(4) as usize;
                g.region1_count = bits.get(3) as usize;
            }
            if !lsf {
                g.preflag = bits.bit();
            }
            g.scale_shift = bits.get(1) + 1;
            g.count1_table = bits.get(1) as u8;
            info.granules[gr][ch] = g;
        }
    }
    Ok(info)
}

fn read_scale_factors(
    h: &Header,
    bits: &mut Bits,
    g: &mut Granule,
    first: &Granule,
    scfsi: [bool; 4],
    granule: usize,
    ch: usize,
) {
    let mut sf = [0u8; 40];
    if !h.is_lsf() {
        let (len1, len2) = SLEN[g.scalefac_compress as usize];
        if g.is_short() {
            let n1 = if g.mixed { 17 } else { 18 };
            for (i, s) in sf.iter_mut().enumerate().take(n1 + 18) {
                *s = bits.get(if i < n1 { len1 } else { len2 }) as u8;
            }
        } else {
            for (band, (start, end)) in [(0, 6), (6, 11), (11, 16), (16, 21)]
                .into_iter()
                .enumerate()
            {
                let len = if band < 2 { len1 } else { len2 };
                if granule == 1 && scfsi[band] {
                    sf[start..end].copy_from_slice(&first.sf.0[start..end]);
                } else {
                    for s in &mut sf[start..end] {
                        *s = bits.get(len) as u8;
                    }
                }
            }
        }
    } else {
        let intensity_right = h.mode_ext & 1 != 0 && ch == 1;
        let compress = g.scalefac_compress;
        let (set, len) = if !intensity_right {
            if compress < 400 {
                (
                    0,
                    [
                        (compress >> 4) / 5,
                        (compress >> 4) % 5,
                        (compress & 15) >> 2,
                        compress & 3,
                    ],
                )
            } else if compress < 500 {
                let c = compress - 400;
                (1, [(c >> 2) / 5, (c >> 2) % 5, c & 3, 0])
            } else {
                let c = compress - 500;
                g.preflag = true;
                (2, [c / 3, c % 3, 0, 0])
            }
        } else {
            let c = compress >> 1;
            if c < 180 {
                (3, [c / 36, (c % 36) / 6, (c % 36) % 6, 0])
            } else if c < 244 {
                let c = c - 180;
                (4, [(c & 63) >> 4, (c & 15) >> 2, c & 3, 0])
            } else {
                let c = c - 244;
                (5, [c / 3, c % 3, 0, 0])
            }
        };
        let class = match (g.is_short(), g.mixed) {
            (false, _) => 0,
            (true, false) => 1,
            (true, true) => 2,
        };
        let mut at = 0;
        for (count, bits_per) in LSF_PARTITIONS[set][class].into_iter().zip(len) {
            for _ in 0..count {
                if at < sf.len() {
                    sf[at] = if bits_per > 0 {
                        bits.get(bits_per) as u8
                    } else {
                        0
                    };
                    at += 1;
                }
            }
        }
    }
    g.sf = Sf(sf);
}

fn region_ends(h: &Header, g: &Granule) -> [usize; 3] {
    let long = &SFB_LONG_WIDTHS[h.rate_index * 22..h.rate_index * 22 + 22];
    let edge = |bands: usize| {
        long[..bands.min(22)]
            .iter()
            .map(|&w| usize::from(w))
            .sum::<usize>()
    };
    if g.switching {
        let first = if g.is_short() {
            let short = &SFB_SHORT_WIDTHS[h.rate_index * 13..h.rate_index * 13 + 3];
            3 * short.iter().map(|&w| usize::from(w)).sum::<usize>()
        } else {
            edge(8)
        };
        [first, 576, 576]
    } else {
        [
            edge(g.region0_count + 1),
            edge(g.region0_count + g.region1_count + 2),
            576,
        ]
    }
}

fn read_spectrum(
    h: &Header,
    bits: &mut Bits,
    g: &Granule,
    end_bit: usize,
    lines: &mut [i32; 576],
) -> Result<()> {
    let tables = huffman::tables();
    let big_end = (g.big_values * 2).min(576);
    let ends = region_ends(h, g);
    let mut at = 0;
    for (region, &limit) in ends.iter().enumerate() {
        let stop = limit.min(big_end).max(at);
        let tree = tables.pair(usize::from(g.table_select[region]));
        match tree {
            None => at = stop,
            Some(tree) => {
                while at < stop {
                    let index = tree
                        .decode(bits)
                        .ok_or(Error::Malformed("mp3 huffman code"))?;
                    let (mut x, mut y) = (index / tree.dim, index % tree.dim);
                    let value = |v: &mut u32, bits: &mut Bits| -> i32 {
                        if tree.linbits > 0 && *v == 15 {
                            *v += bits.get(tree.linbits);
                        }
                        if *v != 0 && bits.bit() {
                            -(*v as i32)
                        } else {
                            *v as i32
                        }
                    };
                    lines[at] = value(&mut x, bits);
                    lines[at + 1] = value(&mut y, bits);
                    at += 2;
                }
            }
        }
    }
    let quad = if g.count1_table == 0 {
        &tables.quad_a
    } else {
        &tables.quad_b
    };
    while at + 4 <= 576 && bits.position() < end_bit {
        let Some(code) = quad.decode(bits) else { break };
        let mut quad_values = [0i32; 4];
        for (k, v) in quad_values.iter_mut().enumerate() {
            if code >> (3 - k) & 1 == 1 {
                *v = if bits.bit() { -1 } else { 1 };
            }
        }
        if bits.position() > end_bit {
            break;
        }
        lines[at..at + 4].copy_from_slice(&quad_values);
        at += 4;
    }
    Ok(())
}

fn band_scales(h: &Header, g: &Granule, scale: &mut [f32; 576]) {
    let (long_end, short_start) = g.band_split(h.rate_index);
    let gain = g.global_gain - 210;
    let long = &SFB_LONG_WIDTHS[h.rate_index * 22..h.rate_index * 22 + 22];
    let short = &SFB_SHORT_WIDTHS[h.rate_index * 13..h.rate_index * 13 + 13];
    let quarter = |e: i32| (f64::from(e) / 4.0).exp2() as f32;
    let mut at = 0;
    let mut fill = |len: usize, e: i32, at: &mut usize| {
        let s = quarter(e);
        let end = (*at + len).min(576);
        scale[*at..end].fill(s);
        *at = end;
    };
    for band in 0..long_end {
        let pre = if g.preflag {
            i32::from(PRETAB[band])
        } else {
            0
        };
        let e = gain - ((i32::from(g.sf.0[band]) + pre) << g.scale_shift);
        fill(usize::from(long[band]), e, &mut at);
    }
    let mut k = long_end;
    for band in short_start..13 {
        for w in 0..3 {
            let e = gain
                - (i32::from(g.subblock_gain[w]) << 3)
                - (i32::from(g.sf.0[k]) << g.scale_shift);
            k += 1;
            fill(usize::from(short[band]), e, &mut at);
        }
    }
    scale[at..].fill(0.0);
}

fn is_ratios(h: &Header, right: &Granule) -> (Vec<(f32, f32)>, u8) {
    if h.is_lsf() {
        let step = 2f64.powf(-f64::from((right.scalefac_compress & 1) + 1) / 4.0);
        let table = (0..16)
            .map(|j| {
                let p = |n: i32| step.powi(n) as f32;
                if j % 2 == 1 {
                    (p((j + 1) / 2), 1.0)
                } else {
                    (1.0, p(j / 2))
                }
            })
            .collect();
        (table, 16)
    } else {
        let table = (0..7)
            .map(|j| {
                let ratio = (f64::from(j) * std::f64::consts::PI / 12.0).tan();
                ((ratio / (1.0 + ratio)) as f32, (1.0 / (1.0 + ratio)) as f32)
            })
            .collect();
        (table, 7)
    }
}

fn joint_stereo(h: &Header, right: &Granule, left_xr: &mut [f32; 576], right_xr: &mut [f32; 576]) {
    let intensity = h.mode_ext & 1 != 0;
    let ms = h.mode_ext & 2 != 0;
    let root_half = std::f32::consts::FRAC_1_SQRT_2;
    let mid_side = |a: &mut [f32], b: &mut [f32]| {
        for (l, r) in a.iter_mut().zip(b.iter_mut()) {
            let (m, s) = (*l, *r);
            *l = (m + s) * root_half;
            *r = (m - s) * root_half;
        }
    };
    if !intensity {
        if ms {
            mid_side(left_xr, right_xr);
        }
        return;
    }
    let (ratios, max) = is_ratios(h, right);
    let (long_end, short_start) = right.band_split(h.rate_index);
    let long = &SFB_LONG_WIDTHS[h.rate_index * 22..h.rate_index * 22 + 22];
    let short = &SFB_SHORT_WIDTHS[h.rate_index * 13..h.rate_index * 13 + 13];
    let band = |l: &mut [f32], r: &mut [f32], found: &mut bool, sf: u8| {
        if !*found {
            if r.iter().any(|&v| v != 0.0) {
                *found = true;
            } else if sf < max {
                let (kl, kr) = ratios[usize::from(sf)];
                for (a, b) in l.iter_mut().zip(r.iter_mut()) {
                    let x = *a;
                    *a = x * kl;
                    *b = x * kr;
                }
                return;
            }
        }
        if ms {
            mid_side(l, r);
        }
    };
    let long_lines: usize = long[..long_end].iter().map(|&w| usize::from(w)).sum();
    let mut found = [false; 3];
    if short_start < 13 {
        let mut starts = [0usize; 14];
        for b in short_start..13 {
            starts[b + 1] = starts[b] + 3 * usize::from(short[b]);
        }
        for b in (short_start..13).rev() {
            let len = usize::from(short[b]);
            for w in (0..3).rev() {
                let at = long_lines + starts[b] + w * len;
                let sf_band = b.min(11);
                let sf = right.sf.0[long_end + 3 * (sf_band - short_start) + w];
                band(
                    &mut left_xr[at..at + len],
                    &mut right_xr[at..at + len],
                    &mut found[w],
                    sf,
                );
            }
        }
    }
    let mut any = found[0] | found[1] | found[2];
    let mut end = long_lines;
    for b in (0..long_end).rev() {
        let len = usize::from(long[b]);
        end -= len;
        let sf = right.sf.0[b.min(20)];
        band(
            &mut left_xr[end..end + len],
            &mut right_xr[end..end + len],
            &mut any,
            sf,
        );
    }
}

fn reorder(h: &Header, g: &Granule, xr: &mut [f32; 576]) {
    let (long_end, short_start) = g.band_split(h.rate_index);
    let long = &SFB_LONG_WIDTHS[h.rate_index * 22..h.rate_index * 22 + 22];
    let short = &SFB_SHORT_WIDTHS[h.rate_index * 13..h.rate_index * 13 + 13];
    let mut at: usize = long[..long_end].iter().map(|&w| usize::from(w)).sum();
    let source = *xr;
    for band in short_start..13 {
        let len = usize::from(short[band]);
        for w in 0..3 {
            for i in 0..len {
                if at + 3 * i + w < 576 && at + w * len + i < 576 {
                    xr[at + 3 * i + w] = source[at + w * len + i];
                }
            }
        }
        at += 3 * len;
    }
}

fn antialias(g: &Granule, xr: &mut [f32; 576]) {
    let c = constants();
    let boundaries = if g.is_short() {
        if !g.mixed {
            return;
        }
        1
    } else {
        31
    };
    for sb in 1..=boundaries {
        for i in 0..8 {
            let (lo, hi) = (18 * sb - 1 - i, 18 * sb + i);
            let (a, b) = (xr[lo], xr[hi]);
            xr[lo] = a * c.alias_cs[i] - b * c.alias_ca[i];
            xr[hi] = b * c.alias_cs[i] + a * c.alias_ca[i];
        }
    }
}

fn hybrid(
    g: &Granule,
    xr: &[f32; 576],
    overlap: &mut [[f32; 18]; 32],
    slots: &mut [[f32; 32]; 18],
) {
    let c = constants();
    for sb in 0..32 {
        let input = &xr[sb * 18..sb * 18 + 18];
        let short = g.is_short() && !(g.mixed && sb < 2);
        let mut z = [0f32; 36];
        if input.iter().all(|&v| v == 0.0) {
        } else if short {
            for w in 0..3 {
                for i in 0..12 {
                    let mut sum = 0f32;
                    for k in 0..6 {
                        sum += input[3 * k + w] * c.imdct12[i][k];
                    }
                    z[6 + 6 * w + i] += sum * c.window12[i];
                }
            }
        } else {
            let window = &c.window36[if g.is_short() {
                0
            } else {
                usize::from(g.block_type)
            }];
            for (i, out) in z.iter_mut().enumerate() {
                let mut sum = 0f32;
                for k in 0..18 {
                    sum += input[k] * c.imdct36[i][k];
                }
                *out = sum * window[i];
            }
        }
        for t in 0..18 {
            let mut v = z[t] + overlap[sb][t];
            overlap[sb][t] = z[t + 18];
            if sb % 2 == 1 && t % 2 == 1 {
                v = -v;
            }
            slots[t][sb] = v;
        }
    }
}

#[derive(Default)]
pub struct Layer3 {
    reservoir: Vec<u8>,
    overlap: [[[f32; 18]; 32]; 2],
    synth: [Synth; 2],
}

impl Layer3 {
    pub fn reset(&mut self) {
        *self = Self::default();
    }

    /// Decodes one frame, appending interleaved samples to `out`.
    pub fn decode(&mut self, h: &Header, frame: &[u8], out: &mut Vec<f32>) -> Result<()> {
        let channels = h.channels();
        let side_start = 4 + if h.has_crc { 2 } else { 0 };
        let main_start = side_start + h.side_info_len();
        if frame.len() < main_start {
            return Err(Error::Truncated);
        }
        let info = parse_side_info(h, &frame[side_start..main_start])?;
        let main = &frame[main_start..frame.len().min(h.frame_len).max(main_start)];
        let enough = info.main_data_begin <= self.reservoir.len();
        let mut data = Vec::with_capacity(info.main_data_begin + main.len());
        if enough {
            data.extend_from_slice(&self.reservoir[self.reservoir.len() - info.main_data_begin..]);
        }
        data.extend_from_slice(main);
        self.reservoir.extend_from_slice(main);
        let keep = self.reservoir.len().saturating_sub(511);
        self.reservoir.drain(..keep);

        let granules = if h.is_lsf() { 1 } else { 2 };
        let base = out.len();
        out.resize(base + granules * 576 * channels, 0.0);
        if !enough {
            self.overlap = Default::default();
            return Ok(());
        }
        let mut bits = Bits::new(&data);
        let mut first = [Granule::default(); 2];
        let mut slots = [[[0f32; 32]; 18]; 2];
        for gr in 0..granules {
            let mut xr = [[0f32; 576]; 2];
            let mut used = [Granule::default(); 2];
            for ch in 0..channels {
                let mut g = info.granules[gr][ch];
                let start = bits.position();
                let end = start + g.part23_bits;
                read_scale_factors(h, &mut bits, &mut g, &first[ch], info.scfsi[ch], gr, ch);
                let mut lines = [0i32; 576];
                read_spectrum(h, &mut bits, &g, end, &mut lines)?;
                bits.seek(end);
                let mut scale = [0f32; 576];
                band_scales(h, &g, &mut scale);
                let pow43 = &constants().pow43;
                for i in 0..576 {
                    let v = lines[i];
                    if v != 0 {
                        let magnitude = pow43[v.unsigned_abs() as usize] * scale[i];
                        xr[ch][i] = if v < 0 { -magnitude } else { magnitude };
                    }
                }
                if gr == 0 {
                    first[ch] = g;
                }
                used[ch] = g;
            }
            if channels == 2 && h.mode == Mode::Joint && h.mode_ext != 0 {
                let [left, right] = &mut xr;
                joint_stereo(h, &used[1], left, right);
            }
            for ch in 0..channels {
                let g = &used[ch];
                if g.is_short() {
                    reorder(h, g, &mut xr[ch]);
                }
                antialias(g, &mut xr[ch]);
                hybrid(g, &xr[ch], &mut self.overlap[ch], &mut slots[ch]);
                for t in 0..18 {
                    let mut pcm = [0f32; 32];
                    self.synth[ch].push(&slots[ch][t], &mut pcm);
                    for (j, &sample) in pcm.iter().enumerate() {
                        out[base + (gr * 576 + t * 32 + j) * channels + ch] = sample;
                    }
                }
            }
        }
        Ok(())
    }
}
