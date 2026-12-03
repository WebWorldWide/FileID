//! CELT decoder (RFC 6716 section 4.3): MDCT-based coding of music and full-bandwidth speech.
//!
//! The mode is the standard 48 kHz, 20 ms, 120-sample-overlap mode; arithmetic is floating point.

mod bands;
mod mdct;
mod plc;
mod pvq;
mod rate;
pub(super) mod tables;

use super::range::{BITRES, RangeDecoder};
use bands::{BandParams, anti_collapse, denormalise_bands, quant_all_bands};
use mdct::{Imdct, MAX_LM, OVERLAP, SHORT_MDCT};
use rate::{MAX_FINE_BITS, band_width, compute_allocation, init_caps};
use tables::{E_PROB_MODEL, TF_SELECT_TABLE, WINDOW_120};

pub const NB_EBANDS: usize = 21;
const DECODE_BUFFER_SIZE: usize = 2048;
const COMBFILTER_MINPERIOD: i32 = 15;
const SPREAD_NORMAL: usize = 2;
const PREEMPH: f32 = 0.850_006_1;
const PRED_COEF: [f32; 4] = [
    29440.0 / 32768.0,
    26112.0 / 32768.0,
    21248.0 / 32768.0,
    16384.0 / 32768.0,
];
const BETA_COEF: [f32; 4] = [
    30147.0 / 32768.0,
    22282.0 / 32768.0,
    12124.0 / 32768.0,
    6554.0 / 32768.0,
];
const BETA_INTRA: f32 = 4915.0 / 32768.0;
const SMALL_ENERGY_ICDF: [u8; 3] = [2, 1, 0];
const SPREAD_ICDF: [u8; 4] = [25, 23, 2, 0];
const TRIM_ICDF: [u8; 11] = [126, 124, 119, 109, 87, 41, 19, 9, 4, 2, 0];
const TAPSET_ICDF: [u8; 3] = [2, 1, 0];
const COMB_GAINS: [[f32; 3]; 3] = [
    [0.306_640_62, 0.217_041_02, 0.129_638_67],
    [0.463_867_2, 0.268_066_4, 0.0],
    [0.799_804_7, 0.100_097_66, 0.0],
];

#[derive(Debug)]
pub enum Error {
    FrameSize,
    Corrupt,
}

pub struct Decoder {
    channels: usize,
    pub stream_channels: usize,
    pub start: usize,
    pub end: usize,
    rng: u32,
    decode_mem: [Vec<f32>; 2],
    old_band_e: [f32; 2 * NB_EBANDS],
    old_log_e: [f32; 2 * NB_EBANDS],
    old_log_e2: [f32; 2 * NB_EBANDS],
    background_log_e: [f32; 2 * NB_EBANDS],
    postfilter_period: i32,
    postfilter_period_old: i32,
    postfilter_gain: f32,
    postfilter_gain_old: f32,
    postfilter_tapset: usize,
    postfilter_tapset_old: usize,
    preemph_mem: [f32; 2],
    lpc: [[f32; plc::LPC_ORDER]; 2],
    last_pitch_index: usize,
    loss_duration: usize,
    skip_plc: bool,
    prefilter_and_fold: bool,
    disable_inv: bool,
    imdct: Imdct,
}

fn laplace_decode(rd: &mut RangeDecoder, mut fs: u32, decay: i32) -> i32 {
    const MINP: u32 = 1;
    let mut val = 0i32;
    let fm = rd.decode_bin(15);
    let mut fl = 0u32;
    if fm >= fs {
        val += 1;
        fl = fs;
        let ft = 32768 - MINP * 32 - fs;
        fs = ((ft * (16384 - decay) as u32) >> 15) + MINP;
        while fs > MINP && fm >= fl + 2 * fs {
            fs *= 2;
            fl += fs;
            fs = ((fs - 2 * MINP).wrapping_mul(decay as u32) >> 15) + MINP;
            val += 1;
        }
        if fs <= MINP {
            let di = (fm - fl) >> 1;
            val += di as i32;
            fl += 2 * di * MINP;
        }
        if fm < fl + fs {
            val = -val;
        } else {
            fl += fs;
        }
    }
    rd.update(fl, (fl + fs).min(32768), 32768);
    val
}

#[allow(clippy::too_many_arguments)]
fn comb_filter(
    buf: &mut [f32],
    off: usize,
    t0: i32,
    t1: i32,
    n: usize,
    g0: f32,
    g1: f32,
    tapset0: usize,
    tapset1: usize,
    overlap: usize,
) {
    if g0 == 0.0 && g1 == 0.0 {
        return;
    }
    let t0 = t0.max(COMBFILTER_MINPERIOD) as usize;
    let t1 = t1.max(COMBFILTER_MINPERIOD) as usize;
    let (g00, g01, g02) = (
        g0 * COMB_GAINS[tapset0][0],
        g0 * COMB_GAINS[tapset0][1],
        g0 * COMB_GAINS[tapset0][2],
    );
    let (g10, g11, g12) = (
        g1 * COMB_GAINS[tapset1][0],
        g1 * COMB_GAINS[tapset1][1],
        g1 * COMB_GAINS[tapset1][2],
    );
    let at = |k: isize| (off as isize + k) as usize;
    let mut x1 = buf[at(1 - t1 as isize)];
    let mut x2 = buf[at(-(t1 as isize))];
    let mut x3 = buf[at(-1 - t1 as isize)];
    let mut x4 = buf[at(-2 - t1 as isize)];
    let overlap = if g0 == g1 && t0 == t1 && tapset0 == tapset1 {
        0
    } else {
        overlap
    };
    let mut i = 0;
    while i < overlap {
        let x0 = buf[at(i as isize - t1 as isize + 2)];
        let w = WINDOW_120[i];
        let f = w * w;
        let a = 1.0 - f;
        let p = |k: isize| buf[at(i as isize - t0 as isize + k)];
        let y = buf[at(i as isize)]
            + (a * g00) * p(0)
            + (a * g01) * (p(1) + p(-1))
            + (a * g02) * (p(2) + p(-2))
            + (f * g10) * x2
            + (f * g11) * (x1 + x3)
            + (f * g12) * (x0 + x4);
        buf[at(i as isize)] = y.clamp(-3e8, 3e8);
        x4 = x3;
        x3 = x2;
        x2 = x1;
        x1 = x0;
        i += 1;
    }
    if g1 == 0.0 {
        return;
    }
    while i < n {
        let x0 = buf[at(i as isize - t1 as isize + 2)];
        let y = buf[at(i as isize)] + g10 * x2 + g11 * (x1 + x3) + g12 * (x0 + x4);
        buf[at(i as isize)] = y.clamp(-3e8, 3e8);
        x4 = x3;
        x3 = x2;
        x2 = x1;
        x1 = x0;
        i += 1;
    }
}

impl Decoder {
    pub fn new(channels: usize) -> Self {
        let mut dec = Self {
            channels,
            stream_channels: channels,
            start: 0,
            end: NB_EBANDS,
            rng: 0,
            decode_mem: [
                vec![0.0; DECODE_BUFFER_SIZE + OVERLAP],
                vec![0.0; DECODE_BUFFER_SIZE + OVERLAP],
            ],
            old_band_e: [0.0; 2 * NB_EBANDS],
            old_log_e: [-28.0; 2 * NB_EBANDS],
            old_log_e2: [-28.0; 2 * NB_EBANDS],
            background_log_e: [0.0; 2 * NB_EBANDS],
            postfilter_period: 0,
            postfilter_period_old: 0,
            postfilter_gain: 0.0,
            postfilter_gain_old: 0.0,
            postfilter_tapset: 0,
            postfilter_tapset_old: 0,
            preemph_mem: [0.0; 2],
            lpc: [[0.0; plc::LPC_ORDER]; 2],
            last_pitch_index: 0,
            loss_duration: 0,
            skip_plc: true,
            prefilter_and_fold: false,
            disable_inv: channels == 1,
            imdct: Imdct::new(),
        };
        dec.reset();
        dec
    }

    pub fn reset(&mut self) {
        for mem in &mut self.decode_mem {
            mem.fill(0.0);
        }
        self.old_band_e = [0.0; 2 * NB_EBANDS];
        self.old_log_e = [-28.0; 2 * NB_EBANDS];
        self.old_log_e2 = [-28.0; 2 * NB_EBANDS];
        self.background_log_e = [0.0; 2 * NB_EBANDS];
        self.rng = 0;
        self.postfilter_period = 0;
        self.postfilter_period_old = 0;
        self.postfilter_gain = 0.0;
        self.postfilter_gain_old = 0.0;
        self.postfilter_tapset = 0;
        self.postfilter_tapset_old = 0;
        self.preemph_mem = [0.0; 2];
        self.lpc = [[0.0; plc::LPC_ORDER]; 2];
        self.last_pitch_index = 0;
        self.loss_duration = 0;
        self.skip_plc = true;
        self.prefilter_and_fold = false;
    }

    fn unquant_coarse_energy(&mut self, intra: bool, lm: usize, rd: &mut RangeDecoder) {
        let model = &E_PROB_MODEL[(lm * 2 + usize::from(intra)) * 42..];
        let (coef, beta) = if intra {
            (0.0, BETA_INTRA)
        } else {
            (PRED_COEF[lm], BETA_COEF[lm])
        };
        let budget = rd.storage() as i32 * 8;
        let mut prev = [0f32; 2];
        for i in self.start..self.end {
            for c in 0..self.stream_channels {
                let tell = rd.tell();
                let qi = if budget - tell >= 15 {
                    let pi = 2 * i.min(20);
                    laplace_decode(rd, u32::from(model[pi]) << 7, i32::from(model[pi + 1]) << 6)
                } else if budget - tell >= 2 {
                    let qi = rd.icdf(&SMALL_ENERGY_ICDF, 2) as i32;
                    (qi >> 1) ^ -(qi & 1)
                } else if budget - tell >= 1 {
                    -i32::from(rd.bit_logp(1))
                } else {
                    -1
                };
                let q = qi as f32;
                let slot = &mut self.old_band_e[i + c * NB_EBANDS];
                *slot = slot.max(-9.0);
                let tmp = (coef * *slot + prev[c] + q).max(-28.0);
                *slot = tmp;
                prev[c] = prev[c] + q - beta * q;
            }
        }
    }

    fn tf_decode(
        &self,
        is_transient: bool,
        lm: usize,
        rd: &mut RangeDecoder,
        tf_res: &mut [i32; NB_EBANDS],
    ) {
        let mut budget = rd.storage() as u32 * 8;
        let mut tell = rd.tell() as u32;
        let mut logp = if is_transient { 2 } else { 4 };
        let tf_select_rsv = lm > 0 && tell + logp < budget;
        budget -= u32::from(tf_select_rsv);
        let mut curr = 0;
        let mut tf_changed = 0;
        for slot in tf_res.iter_mut().take(self.end).skip(self.start) {
            if tell + logp <= budget {
                curr ^= i32::from(rd.bit_logp(logp));
                tell = rd.tell() as u32;
                tf_changed |= curr;
            }
            *slot = curr;
            logp = if is_transient { 4 } else { 5 };
        }
        let row = &TF_SELECT_TABLE[lm * 8..lm * 8 + 8];
        let base = 4 * usize::from(is_transient);
        let mut tf_select = 0;
        if tf_select_rsv && row[base + tf_changed as usize] != row[base + 2 + tf_changed as usize] {
            tf_select = usize::from(rd.bit_logp(1));
        }
        for slot in tf_res.iter_mut().take(self.end).skip(self.start) {
            *slot = i32::from(row[base + 2 * tf_select + *slot as usize]);
        }
    }

    fn unquant_fine_energy(&mut self, fine_quant: &[i32; NB_EBANDS], rd: &mut RangeDecoder) {
        for i in self.start..self.end {
            if fine_quant[i] <= 0 {
                continue;
            }
            for c in 0..self.stream_channels {
                let q2 = rd.bits(fine_quant[i] as u32) as f32;
                let offset =
                    (q2 + 0.5) * (1u32 << (14 - fine_quant[i])) as f32 * (1.0 / 16384.0) - 0.5;
                self.old_band_e[i + c * NB_EBANDS] += offset;
            }
        }
    }

    fn unquant_energy_finalise(
        &mut self,
        fine_quant: &[i32; NB_EBANDS],
        fine_priority: &[i32; NB_EBANDS],
        mut bits_left: i32,
        rd: &mut RangeDecoder,
    ) {
        for prio in 0..2 {
            let mut i = self.start;
            while i < self.end && bits_left >= self.stream_channels as i32 {
                if fine_quant[i] >= MAX_FINE_BITS || fine_priority[i] != prio {
                    i += 1;
                    continue;
                }
                for c in 0..self.stream_channels {
                    let q2 = rd.bits(1) as f32;
                    let offset =
                        (q2 - 0.5) * (1u32 << (14 - fine_quant[i] - 1)) as f32 * (1.0 / 16384.0);
                    self.old_band_e[i + c * NB_EBANDS] += offset;
                    bits_left -= 1;
                }
                i += 1;
            }
        }
    }

    fn synthesis(
        &mut self,
        x: &[f32],
        eff_end: usize,
        is_transient: bool,
        lm: usize,
        silence: bool,
        c_stream: usize,
    ) {
        let cc = self.channels;
        let m = 1usize << lm;
        let n = SHORT_MDCT << lm;
        let (b, nb, shift) = if is_transient {
            (m, SHORT_MDCT, MAX_LM)
        } else {
            (1, SHORT_MDCT << lm, MAX_LM - lm)
        };
        let mut freq = vec![0f32; n];
        let mut freq2 = vec![0f32; n];
        let base = DECODE_BUFFER_SIZE - n;
        let start = self.start;
        let transform = |imdct: &Imdct, freq: &[f32], mem: &mut [f32]| {
            for blk in 0..b {
                imdct.backward(&freq[blk..], b, &mut mem[base + nb * blk..], shift);
            }
        };
        if cc == 2 && c_stream == 1 {
            denormalise_bands(x, &mut freq, &self.old_band_e, start, eff_end, m, silence);
            for c in 0..2 {
                transform(&self.imdct, &freq, &mut self.decode_mem[c]);
            }
        } else if cc == 1 && c_stream == 2 {
            denormalise_bands(x, &mut freq, &self.old_band_e, start, eff_end, m, silence);
            denormalise_bands(
                &x[n..],
                &mut freq2,
                &self.old_band_e[NB_EBANDS..],
                start,
                eff_end,
                m,
                silence,
            );
            for i in 0..n {
                freq[i] = 0.5 * freq[i] + 0.5 * freq2[i];
            }
            transform(&self.imdct, &freq, &mut self.decode_mem[0]);
        } else {
            for c in 0..cc {
                denormalise_bands(
                    &x[c * n..],
                    &mut freq,
                    &self.old_band_e[c * NB_EBANDS..],
                    start,
                    eff_end,
                    m,
                    silence,
                );
                transform(&self.imdct, &freq, &mut self.decode_mem[c]);
            }
        }
        for mem in self.decode_mem.iter_mut().take(cc) {
            for v in &mut mem[base..base + n] {
                *v = v.clamp(-3e8, 3e8);
            }
        }
    }

    fn deemphasis(&mut self, n: usize, pcm: &mut [f32]) {
        let base = DECODE_BUFFER_SIZE - n;
        let cc = self.channels;
        for ch in 0..cc {
            let mut mem = self.preemph_mem[ch];
            for j in 0..n {
                let tmp = self.decode_mem[ch][base + j] + 1e-30 + mem;
                mem = PREEMPH * tmp;
                pcm[j * cc + ch] = tmp * (1.0 / 32768.0);
            }
            self.preemph_mem[ch] = mem;
        }
    }

    /// Conceals a missing frame of `frame_size` samples.
    pub fn conceal(&mut self, frame_size: usize, pcm: &mut [f32]) -> Result<usize, Error> {
        let lm = (0..=MAX_LM)
            .find(|&lm| SHORT_MDCT << lm == frame_size)
            .ok_or(Error::FrameSize)?;
        self.decode_lost(lm, pcm);
        Ok(frame_size)
    }

    /// Decodes one CELT frame of `frame_size` samples (a multiple of 2.5 ms at 48 kHz) from `rd`, whose packet is
    /// `len` bytes, and writes interleaved samples scaled to +-1.0 into `pcm`.
    pub fn decode(
        &mut self,
        rd: &mut RangeDecoder,
        len: usize,
        pcm: &mut [f32],
        frame_size: usize,
    ) -> Result<usize, Error> {
        let lm = (0..=MAX_LM)
            .find(|&lm| SHORT_MDCT << lm == frame_size)
            .ok_or(Error::FrameSize)?;
        if len > 1275 {
            return Err(Error::Corrupt);
        }
        if len <= 1 {
            self.decode_lost(lm, pcm);
            return Ok(frame_size);
        }
        if self.loss_duration == 0 {
            self.skip_plc = false;
        }
        let cc = self.channels;
        let c = self.stream_channels;
        let m = 1usize << lm;
        let n = m * SHORT_MDCT;
        let start = self.start;
        let end = self.end;
        let eff_end = end.min(NB_EBANDS);

        if c == 1 {
            for i in 0..NB_EBANDS {
                self.old_band_e[i] = self.old_band_e[i].max(self.old_band_e[NB_EBANDS + i]);
            }
        }
        let total_bits = len as i32 * 8;
        let mut tell = rd.tell();
        let silence = if tell >= total_bits {
            true
        } else if tell == 1 {
            rd.bit_logp(15)
        } else {
            false
        };
        if silence {
            tell = total_bits;
            rd.nbits_total += tell - rd.tell();
        }
        let mut postfilter_gain = 0f32;
        let mut postfilter_pitch = 0i32;
        let mut postfilter_tapset = 0usize;
        if start == 0 && tell + 16 <= total_bits {
            if rd.bit_logp(1) {
                let octave = rd.uint(6);
                postfilter_pitch = (16 << octave) + rd.bits(4 + octave) as i32 - 1;
                let qg = rd.bits(3);
                if rd.tell() + 2 <= total_bits {
                    postfilter_tapset = rd.icdf(&TAPSET_ICDF, 2);
                }
                postfilter_gain = 0.09375 * (qg + 1) as f32;
            }
            tell = rd.tell();
        }
        let is_transient = if lm > 0 && tell + 3 <= total_bits {
            let flag = rd.bit_logp(3);
            tell = rd.tell();
            flag
        } else {
            false
        };
        let intra_ener = if tell + 3 <= total_bits {
            rd.bit_logp(3)
        } else {
            false
        };
        if !intra_ener && self.loss_duration != 0 {
            let missing = (self.loss_duration >> lm).min(10) as f32;
            let safety = match lm {
                0 => 1.5,
                1 => 0.5,
                _ => 0.0,
            };
            for c in 0..2 {
                for i in start..end {
                    let at = c * NB_EBANDS + i;
                    let e0 = self.old_band_e[at];
                    let (e1, e2) = (self.old_log_e[at], self.old_log_e2[at]);
                    self.old_band_e[at] = if e0 < e1.max(e2) {
                        let slope = (e1 - e0).max(0.5 * (e2 - e0));
                        (e0 - (0.0f32).max((1.0 + missing) * slope)).max(-20.0)
                    } else {
                        e0.min(e1).min(e2)
                    } - safety;
                }
            }
        }
        self.unquant_coarse_energy(intra_ener, lm, rd);
        let mut tf_res = [0i32; NB_EBANDS];
        self.tf_decode(is_transient, lm, rd, &mut tf_res);
        tell = rd.tell();
        let mut spread_decision = SPREAD_NORMAL;
        if tell + 4 <= total_bits {
            spread_decision = rd.icdf(&SPREAD_ICDF, 5);
        }
        let mut cap = [0i32; NB_EBANDS];
        init_caps(&mut cap, lm, c);
        let mut offsets = [0i32; NB_EBANDS];
        let mut dynalloc_logp = 6;
        let mut total_frac_bits = total_bits << BITRES;
        let mut tell_frac = rd.tell_frac() as i32;
        for i in start..end {
            let width = (c as i32 * band_width(i)) << lm;
            let quanta = (width << BITRES).min((6 << BITRES).max(width));
            let mut loop_logp = dynalloc_logp;
            let mut boost = 0;
            while tell_frac + (loop_logp << BITRES) < total_frac_bits && boost < cap[i] {
                let flag = rd.bit_logp(loop_logp as u32);
                tell_frac = rd.tell_frac() as i32;
                if !flag {
                    break;
                }
                boost += quanta;
                total_frac_bits -= quanta;
                loop_logp = 1;
            }
            offsets[i] = boost;
            if boost > 0 {
                dynalloc_logp = 2.max(dynalloc_logp - 1);
            }
        }
        let alloc_trim = if tell_frac + (6 << BITRES) <= total_frac_bits {
            rd.icdf(&TRIM_ICDF, 7) as i32
        } else {
            5
        };
        let mut bits = ((len as i32 * 8) << BITRES) - rd.tell_frac() as i32 - 1;
        let anti_collapse_rsv = if is_transient && lm >= 2 && bits >= ((lm as i32 + 2) << BITRES) {
            1 << BITRES
        } else {
            0
        };
        bits -= anti_collapse_rsv;
        let alloc = compute_allocation(start, end, &offsets, &cap, alloc_trim, bits, c, lm, rd);
        self.unquant_fine_energy(&alloc.fine_quant, rd);

        let mut x = vec![0f32; c * n];
        let params = BandParams {
            start,
            end,
            pulses: &alloc.pulses,
            short_blocks: is_transient,
            spread: spread_decision,
            dual_stereo: alloc.dual_stereo,
            intensity: alloc.intensity,
            tf_res: &tf_res,
            total_bits: len as i32 * (8 << BITRES) - anti_collapse_rsv,
            balance: alloc.balance,
            lm,
            coded_bands: alloc.coded_bands,
            disable_inv: self.disable_inv,
        };
        let collapse_masks = quant_all_bands(&params, &mut x, c, rd, &mut self.rng);
        let anti_collapse_on = anti_collapse_rsv > 0 && rd.bits(1) == 1;
        self.unquant_energy_finalise(
            &alloc.fine_quant,
            &alloc.fine_priority,
            len as i32 * 8 - rd.tell(),
            rd,
        );
        for mem in self.decode_mem.iter_mut().take(cc) {
            mem.copy_within(n..DECODE_BUFFER_SIZE + OVERLAP, 0);
        }
        if anti_collapse_on {
            anti_collapse(
                &mut x,
                &collapse_masks,
                lm,
                c,
                n,
                start,
                end,
                &self.old_band_e,
                &self.old_log_e,
                &self.old_log_e2,
                &alloc.pulses,
                self.rng,
            );
        }
        if silence {
            self.old_band_e[..c * NB_EBANDS].fill(-28.0);
        }
        if self.prefilter_and_fold {
            self.prefilter_and_fold(n);
        }
        self.synthesis(&x, eff_end, is_transient, lm, silence, c);

        let base = DECODE_BUFFER_SIZE - n;
        self.postfilter_period = self.postfilter_period.max(COMBFILTER_MINPERIOD);
        self.postfilter_period_old = self.postfilter_period_old.max(COMBFILTER_MINPERIOD);
        for mem in self.decode_mem.iter_mut().take(cc) {
            comb_filter(
                mem,
                base,
                self.postfilter_period_old,
                self.postfilter_period,
                SHORT_MDCT,
                self.postfilter_gain_old,
                self.postfilter_gain,
                self.postfilter_tapset_old,
                self.postfilter_tapset,
                OVERLAP,
            );
            if lm != 0 {
                comb_filter(
                    mem,
                    base + SHORT_MDCT,
                    self.postfilter_period,
                    postfilter_pitch,
                    n - SHORT_MDCT,
                    self.postfilter_gain,
                    postfilter_gain,
                    self.postfilter_tapset,
                    postfilter_tapset,
                    OVERLAP,
                );
            }
        }
        self.postfilter_period_old = self.postfilter_period;
        self.postfilter_gain_old = self.postfilter_gain;
        self.postfilter_tapset_old = self.postfilter_tapset;
        self.postfilter_period = postfilter_pitch;
        self.postfilter_gain = postfilter_gain;
        self.postfilter_tapset = postfilter_tapset;
        if lm != 0 {
            self.postfilter_period_old = self.postfilter_period;
            self.postfilter_gain_old = self.postfilter_gain;
            self.postfilter_tapset_old = self.postfilter_tapset;
        }

        if c == 1 {
            let (a, b) = self.old_band_e.split_at_mut(NB_EBANDS);
            b.copy_from_slice(a);
        }
        if !is_transient {
            self.old_log_e2 = self.old_log_e;
            self.old_log_e = self.old_band_e;
        } else {
            for i in 0..2 * NB_EBANDS {
                self.old_log_e[i] = self.old_log_e[i].min(self.old_band_e[i]);
            }
        }
        let max_background_increase = ((self.loss_duration + m).min(160) as f32) * 0.001;
        for i in 0..2 * NB_EBANDS {
            self.background_log_e[i] =
                (self.background_log_e[i] + max_background_increase).min(self.old_band_e[i]);
        }
        for ch in 0..2 {
            for i in (0..start).chain(end..NB_EBANDS) {
                self.old_band_e[ch * NB_EBANDS + i] = 0.0;
                self.old_log_e[ch * NB_EBANDS + i] = -28.0;
                self.old_log_e2[ch * NB_EBANDS + i] = -28.0;
            }
        }
        self.rng = rd.rng;

        self.deemphasis(n, pcm);
        self.loss_duration = 0;
        self.prefilter_and_fold = false;
        if rd.tell() > 8 * len as i32 {
            return Err(Error::Corrupt);
        }
        Ok(n)
    }
}
