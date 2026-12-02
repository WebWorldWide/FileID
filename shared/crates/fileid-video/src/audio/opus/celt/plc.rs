//! Concealment for a missing CELT frame: noise shaped by the last energies, or a pitch-period repeat filtered
//! through the last spectral envelope. It runs only for a short bridge across a mode change and for empty packets.

use super::bands::lcg_rand;
use super::mdct::{MAX_LM, OVERLAP, SHORT_MDCT};
use super::pvq::renormalise_vector;
use super::tables::{EBAND_5MS, WINDOW_120};
use super::{COMB_GAINS, COMBFILTER_MINPERIOD, DECODE_BUFFER_SIZE, Decoder, NB_EBANDS, PREEMPH};

pub const LPC_ORDER: usize = 24;
const MAX_PERIOD: usize = 1024;
const PITCH_LAG_MAX: usize = 720;
const PITCH_LAG_MIN: usize = 100;

fn autocorr(x: &[f32], window: &[f32], overlap: usize, lag: usize) -> [f32; LPC_ORDER + 1] {
    let n = x.len();
    let mut windowed;
    let data = if overlap == 0 {
        x
    } else {
        windowed = x.to_vec();
        for i in 0..overlap {
            windowed[i] = x[i] * window[i];
            windowed[n - i - 1] = x[n - i - 1] * window[i];
        }
        &windowed
    };
    let mut ac = [0f32; LPC_ORDER + 1];
    for (k, slot) in ac.iter_mut().enumerate().take(lag + 1) {
        *slot = data[k..].iter().zip(data).map(|(a, b)| a * b).sum();
    }
    ac
}

fn lpc(ac: &[f32], p: usize) -> [f32; LPC_ORDER] {
    let mut lpc = [0f32; LPC_ORDER];
    let mut error = ac[0];
    if ac[0] > 1e-10 {
        for i in 0..p {
            let mut rr = 0f32;
            for j in 0..i {
                rr += lpc[j] * ac[i - j];
            }
            rr += ac[i + 1];
            let r = -rr / error;
            lpc[i] = r;
            for j in 0..(i + 1) >> 1 {
                let (tmp1, tmp2) = (lpc[j], lpc[i - 1 - j]);
                lpc[j] = tmp1 + r * tmp2;
                lpc[i - 1 - j] = tmp2 + r * tmp1;
            }
            error -= r * r * error;
            if error <= 0.001 * ac[0] {
                break;
            }
        }
    }
    lpc
}

fn pitch_downsample(channels: &[Vec<f32>], x_lp: &mut [f32]) {
    let len = DECODE_BUFFER_SIZE;
    let half = len >> 1;
    for (c, x) in channels.iter().enumerate() {
        for i in 1..half {
            let v = 0.25 * x[2 * i - 1] + 0.25 * x[2 * i + 1] + 0.5 * x[2 * i];
            if c == 0 { x_lp[i] = v } else { x_lp[i] += v }
        }
        let v = 0.25 * x[1] + 0.5 * x[0];
        if c == 0 { x_lp[0] = v } else { x_lp[0] += v }
    }
    let mut ac = autocorr(&x_lp[..half], &[], 0, 4);
    ac[0] *= 1.0001;
    for (i, a) in ac.iter_mut().enumerate().take(5).skip(1) {
        *a -= *a * (0.008 * i as f32) * (0.008 * i as f32);
    }
    let mut coef = lpc(&ac, 4);
    let mut tmp = 1f32;
    for c in coef.iter_mut().take(4) {
        tmp *= 0.9;
        *c *= tmp;
    }
    let c1 = 0.8f32;
    let num = [
        coef[0] + 0.8,
        coef[1] + c1 * coef[0],
        coef[2] + c1 * coef[1],
        coef[3] + c1 * coef[2],
        c1 * coef[3],
    ];
    let mut mem = [0f32; 5];
    for v in x_lp.iter_mut().take(half) {
        let sum = *v
            + num[0] * mem[0]
            + num[1] * mem[1]
            + num[2] * mem[2]
            + num[3] * mem[3]
            + num[4] * mem[4];
        mem = [*v, mem[0], mem[1], mem[2], mem[3]];
        *v = sum;
    }
}

fn find_best_pitch(xcorr: &[f32], y: &[f32], len: usize, max_pitch: usize) -> [usize; 2] {
    let mut syy = 1f32;
    let mut best_num = [-1f32; 2];
    let mut best_den = [0f32; 2];
    let mut best_pitch = [0usize, 1];
    for v in &y[..len] {
        syy += v * v;
    }
    for i in 0..max_pitch {
        if xcorr[i] > 0.0 {
            let x16 = xcorr[i] * 1e-12;
            let num = x16 * x16;
            if num * best_den[1] > best_num[1] * syy {
                if num * best_den[0] > best_num[0] * syy {
                    best_num[1] = best_num[0];
                    best_den[1] = best_den[0];
                    best_pitch[1] = best_pitch[0];
                    best_num[0] = num;
                    best_den[0] = syy;
                    best_pitch[0] = i;
                } else {
                    best_num[1] = num;
                    best_den[1] = syy;
                    best_pitch[1] = i;
                }
            }
        }
        syy += y[i + len] * y[i + len] - y[i] * y[i];
        syy = syy.max(1.0);
    }
    best_pitch
}

fn pitch_search(x_lp: &[f32], y: &[f32], len: usize, max_pitch: usize) -> usize {
    let lag = len + max_pitch;
    let x_lp4: Vec<f32> = (0..len >> 2).map(|j| x_lp[2 * j]).collect();
    let y_lp4: Vec<f32> = (0..lag >> 2).map(|j| y[2 * j]).collect();
    let mut xcorr = vec![0f32; max_pitch >> 1];
    for (i, slot) in xcorr.iter_mut().enumerate().take(max_pitch >> 2) {
        *slot = x_lp4.iter().zip(&y_lp4[i..]).map(|(a, b)| a * b).sum();
    }
    let best = find_best_pitch(&xcorr, &y_lp4, len >> 2, max_pitch >> 2);
    for (i, slot) in xcorr.iter_mut().enumerate() {
        *slot = 0.0;
        if (i as i64 - 2 * best[0] as i64).abs() > 2 && (i as i64 - 2 * best[1] as i64).abs() > 2 {
            continue;
        }
        let sum: f32 = x_lp[..len >> 1]
            .iter()
            .zip(&y[i..])
            .map(|(a, b)| a * b)
            .sum();
        *slot = sum.max(-1.0);
    }
    let best = find_best_pitch(&xcorr, y, len >> 1, max_pitch >> 1);
    let offset = if best[0] > 0 && best[0] < (max_pitch >> 1) - 1 {
        let (a, b, c) = (xcorr[best[0] - 1], xcorr[best[0]], xcorr[best[0] + 1]);
        if c - a > 0.7 * (b - a) {
            1
        } else if a - c > 0.7 * (b - c) {
            -1
        } else {
            0
        }
    } else {
        0
    };
    (2 * best[0] as i64 - offset) as usize
}

impl Decoder {
    fn plc_pitch_search(&self) -> usize {
        let mut lp = vec![0f32; DECODE_BUFFER_SIZE >> 1];
        pitch_downsample(&self.decode_mem[..self.channels], &mut lp);
        let pitch = pitch_search(
            &lp[PITCH_LAG_MAX >> 1..],
            &lp,
            DECODE_BUFFER_SIZE - PITCH_LAG_MAX,
            PITCH_LAG_MAX - PITCH_LAG_MIN,
        );
        PITCH_LAG_MAX - pitch
    }

    /// Folds the comb filter's last output back into the overlap so the next real frame starts from a state
    /// consistent with the concealed one.
    pub(super) fn prefilter_and_fold(&mut self, n: usize) {
        let base = DECODE_BUFFER_SIZE - n;
        for c in 0..self.channels {
            let mem = &mut self.decode_mem[c];
            let mut etmp = [0f32; OVERLAP];
            let (g0, g1) = (-self.postfilter_gain_old, -self.postfilter_gain);
            if g0 == 0.0 && g1 == 0.0 {
                etmp.copy_from_slice(&mem[base..base + OVERLAP]);
            } else {
                let t0 = self.postfilter_period_old.max(COMBFILTER_MINPERIOD) as usize;
                let t1 = self.postfilter_period.max(COMBFILTER_MINPERIOD) as usize;
                let _ = t0;
                let taps = COMB_GAINS[self.postfilter_tapset];
                let (g10, g11, g12) = (g1 * taps[0], g1 * taps[1], g1 * taps[2]);
                if g1 == 0.0 {
                    etmp.copy_from_slice(&mem[base..base + OVERLAP]);
                } else {
                    for i in 0..OVERLAP {
                        let at = |k: isize| mem[(base as isize + i as isize + k) as usize];
                        let t = t1 as isize;
                        etmp[i] = (at(0)
                            + g10 * at(-t)
                            + g11 * (at(1 - t) + at(-1 - t))
                            + g12 * (at(2 - t) + at(-2 - t)))
                        .clamp(-3e8, 3e8);
                    }
                }
            }
            for i in 0..OVERLAP / 2 {
                mem[base + i] =
                    WINDOW_120[i] * etmp[OVERLAP - 1 - i] + WINDOW_120[OVERLAP - i - 1] * etmp[i];
            }
        }
    }

    /// Conceals `n` samples (a multiple of 2.5 ms) and writes them as interleaved samples scaled to +-1.0.
    pub(super) fn decode_lost(&mut self, lm: usize, pcm: &mut [f32]) {
        let n = SHORT_MDCT << lm;
        let channels = self.channels;
        let start = self.start;
        let loss_duration = self.loss_duration;
        let noise_based = loss_duration >= 40 || start != 0 || self.skip_plc;
        let base = DECODE_BUFFER_SIZE - n;
        if noise_based {
            let end = self.end;
            let eff_end = end.min(NB_EBANDS).max(start);
            let mut x = vec![0f32; channels * n];
            for mem in self.decode_mem.iter_mut().take(channels) {
                mem.copy_within(n..DECODE_BUFFER_SIZE + OVERLAP, 0);
            }
            if self.prefilter_and_fold {
                self.prefilter_and_fold(n);
            }
            let decay = if loss_duration == 0 { 1.5 } else { 0.5 };
            for c in 0..channels {
                for i in start..end {
                    let at = c * NB_EBANDS + i;
                    self.old_band_e[at] =
                        self.background_log_e[at].max(self.old_band_e[at] - decay);
                }
            }
            let mut seed = self.rng;
            for c in 0..channels {
                for i in start..eff_end {
                    let lo = c * n + ((EBAND_5MS[i] as usize) << lm);
                    let len = ((EBAND_5MS[i + 1] - EBAND_5MS[i]) as usize) << lm;
                    for v in &mut x[lo..lo + len] {
                        seed = lcg_rand(seed);
                        *v = ((seed as i32) >> 20) as f32;
                    }
                    renormalise_vector(&mut x[lo..lo + len], len, 1.0);
                }
            }
            self.rng = seed;
            self.synthesis(&x, eff_end, false, lm, false, channels);
            self.prefilter_and_fold = false;
            self.skip_plc = true;
        } else {
            let mut fade = 1f32;
            let pitch_index = if loss_duration == 0 {
                self.last_pitch_index = self.plc_pitch_search();
                self.last_pitch_index
            } else {
                fade = 0.8;
                self.last_pitch_index
            };
            let exc_length = (2 * pitch_index).min(MAX_PERIOD);
            let mut exc = vec![0f32; MAX_PERIOD + LPC_ORDER];
            for c in 0..channels {
                let buf = &mut self.decode_mem[c];
                exc.copy_from_slice(
                    &buf[DECODE_BUFFER_SIZE - MAX_PERIOD - LPC_ORDER..DECODE_BUFFER_SIZE],
                );
                if loss_duration == 0 {
                    let mut ac = autocorr(&exc[LPC_ORDER..], &WINDOW_120, OVERLAP, LPC_ORDER);
                    ac[0] *= 1.0001;
                    for (i, a) in ac.iter_mut().enumerate().take(LPC_ORDER + 1).skip(1) {
                        *a -= *a * (0.008 * 0.008) * (i * i) as f32;
                    }
                    self.lpc[c] = lpc(&ac, LPC_ORDER);
                }
                let coef = self.lpc[c];
                let first = LPC_ORDER + MAX_PERIOD - exc_length;
                let residual: Vec<f32> = (0..exc_length)
                    .map(|i| {
                        let at = first + i;
                        exc[at]
                            + (0..LPC_ORDER)
                                .map(|k| coef[k] * exc[at - 1 - k])
                                .sum::<f32>()
                    })
                    .collect();
                exc[first..first + exc_length].copy_from_slice(&residual);
                let exc = &exc[LPC_ORDER..];

                let decay_length = exc_length >> 1;
                let (mut e1, mut e2) = (1f32, 1f32);
                for i in 0..decay_length {
                    let a = exc[MAX_PERIOD - decay_length + i];
                    e1 += a * a;
                    let b = exc[MAX_PERIOD - 2 * decay_length + i];
                    e2 += b * b;
                }
                e1 = e1.min(e2);
                let decay = (e1 / e2).sqrt();

                buf.copy_within(n..DECODE_BUFFER_SIZE, 0);
                let extrapolation_offset = MAX_PERIOD - pitch_index;
                let extrapolation_len = n + OVERLAP;
                let mut attenuation = fade * decay;
                let mut s1 = 0f32;
                let mut j = 0;
                for i in 0..extrapolation_len {
                    if j >= pitch_index {
                        j -= pitch_index;
                        attenuation *= decay;
                    }
                    buf[base + i] = attenuation * exc[extrapolation_offset + j];
                    let t = buf[DECODE_BUFFER_SIZE - MAX_PERIOD - n + extrapolation_offset + j];
                    s1 += t * t;
                    j += 1;
                }
                let mut mem = [0f32; LPC_ORDER];
                for (i, m) in mem.iter_mut().enumerate() {
                    *m = buf[base - 1 - i];
                }
                for i in 0..extrapolation_len {
                    let mut sum = buf[base + i];
                    for k in 0..LPC_ORDER {
                        sum -= coef[k] * mem[k];
                    }
                    mem.copy_within(0..LPC_ORDER - 1, 1);
                    mem[0] = sum;
                    buf[base + i] = sum;
                }
                let s2: f32 = buf[base..base + extrapolation_len]
                    .iter()
                    .map(|v| v * v)
                    .sum();
                if s1 <= 0.2 * s2 {
                    buf[base..base + extrapolation_len].fill(0.0);
                } else if s1 < s2 {
                    let ratio = ((s1 + 1.0) / (s2 + 1.0)).sqrt();
                    for i in 0..OVERLAP {
                        let g = 1.0 - WINDOW_120[i] * (1.0 - ratio);
                        buf[base + i] *= g;
                    }
                    for v in &mut buf[base + OVERLAP..base + extrapolation_len] {
                        *v *= ratio;
                    }
                }
            }
            self.prefilter_and_fold = true;
        }
        self.loss_duration = (loss_duration + (1 << lm)).min(10_000);
        self.deemphasis(n, pcm);
        let _ = (MAX_LM, PREEMPH);
    }
}
