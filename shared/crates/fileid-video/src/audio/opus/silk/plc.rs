//! Packet-loss concealment and comfort noise for SILK. Concealment runs only where a frame is missing: for a
//! 5 ms bridge across a mode change and for empty packets.

use super::fix::*;
use super::{
    Channel, FrameParams, LTP_ORDER, MAX_FRAME_LENGTH, MAX_LPC_ORDER, TYPE_NO_VOICE_ACTIVITY,
    TYPE_VOICED, bwexpander, lpc_analysis_filter, lpc_inverse_pred_gain, nlsf2a,
};

const HARM_ATT_Q15: [i32; 2] = [32440, 31130];
const PLC_RAND_ATTENUATE_V_Q15: [i32; 2] = [31130, 26214];
const PLC_RAND_ATTENUATE_UV_Q15: [i32; 2] = [32440, 29491];
const BWE_COEF_Q16: i32 = 64881;
const V_PITCH_GAIN_START_MIN_Q14: i32 = 11469;
const V_PITCH_GAIN_START_MAX_Q14: i32 = 15565;
const MAX_PITCH_LAG_MS: i32 = 18;
const RAND_BUF_SIZE: usize = 128;
const RAND_BUF_MASK: i32 = RAND_BUF_SIZE as i32 - 1;
const LOG2_INV_LPC_GAIN_HIGH_THRES: u32 = 3;
const LOG2_INV_LPC_GAIN_LOW_THRES: u32 = 8;
const PITCH_DRIFT_FAC_Q16: i32 = 655;
const CNG_BUF_MASK_MAX: i32 = 255;
const CNG_GAIN_SMTH_Q16: i32 = 4634;
const CNG_GAIN_SMTH_THRESHOLD_Q16: i32 = 46396;
const CNG_NLSF_SMTH_Q16: i32 = 16348;

pub struct Plc {
    pitch_l_q8: i32,
    ltp_coef_q14: [i16; LTP_ORDER],
    prev_lpc_q12: [i16; MAX_LPC_ORDER],
    last_frame_lost: bool,
    rand_seed: i32,
    rand_scale_q14: i16,
    conc_energy: i32,
    conc_energy_shift: i32,
    prev_ltp_scale_q14: i32,
    prev_gain_q16: [i32; 2],
    fs_khz: i32,
    nb_subfr: usize,
    subfr_length: usize,
}

impl Plc {
    pub fn new() -> Self {
        Self {
            pitch_l_q8: 0,
            ltp_coef_q14: [0; LTP_ORDER],
            prev_lpc_q12: [0; MAX_LPC_ORDER],
            last_frame_lost: false,
            rand_seed: 0,
            rand_scale_q14: 0,
            conc_energy: 0,
            conc_energy_shift: 0,
            prev_ltp_scale_q14: 0,
            prev_gain_q16: [65536; 2],
            fs_khz: 0,
            nb_subfr: 2,
            subfr_length: 20,
        }
    }

    fn reset(&mut self, frame_length: usize) {
        self.pitch_l_q8 = (frame_length as i32) << 7;
        self.prev_gain_q16 = [65536; 2];
        self.subfr_length = 20;
        self.nb_subfr = 2;
    }
}

pub struct Cng {
    exc_buf_q14: [i32; MAX_FRAME_LENGTH],
    smth_nlsf_q15: [i16; MAX_LPC_ORDER],
    synth_state: [i32; MAX_LPC_ORDER],
    smth_gain_q16: i32,
    rand_seed: i32,
    fs_khz: i32,
}

impl Cng {
    pub fn new() -> Self {
        Self {
            exc_buf_q14: [0; MAX_FRAME_LENGTH],
            smth_nlsf_q15: [0; MAX_LPC_ORDER],
            synth_state: [0; MAX_LPC_ORDER],
            smth_gain_q16: 0,
            rand_seed: 3_176_576,
            fs_khz: 0,
        }
    }

    fn reset(&mut self, lpc_order: usize) {
        let step = i32::from(i16::MAX) / (lpc_order as i32 + 1);
        let mut acc = 0;
        for slot in self.smth_nlsf_q15.iter_mut().take(lpc_order) {
            acc += step;
            *slot = acc as i16;
        }
        self.smth_gain_q16 = 0;
        self.rand_seed = 3_176_576;
    }
}

fn rand(seed: i32) -> i32 {
    907_633_515i32.wrapping_add(seed.wrapping_mul(196_314_165))
}

fn sum_sqr_shift(x: &[i16]) -> (i32, i32) {
    let len = x.len() as i32;
    let mut shift = 31 - clz32(len);
    let accumulate = |shift: i32| {
        let mut nrg = 0u32;
        let (pairs, rest) = x.as_chunks::<2>();
        for pair in pairs {
            let tmp = (smulbb(i32::from(pair[0]), i32::from(pair[0])) as u32)
                .wrapping_add((i32::from(pair[1]) * i32::from(pair[1])) as u32);
            nrg = nrg.wrapping_add(tmp >> shift);
        }
        if let [last] = rest {
            nrg = nrg.wrapping_add((i32::from(*last) * i32::from(*last)) as u32 >> shift);
        }
        nrg as i32
    };
    let mut nrg = len;
    {
        let probe = accumulate(shift);
        nrg = nrg.wrapping_add(probe);
    }
    shift = (shift + 3 - clz32(nrg)).max(0);
    (accumulate(shift), shift)
}

fn sqrt_approx(x: i32) -> i32 {
    if x <= 0 {
        return 0;
    }
    let lz = clz32(x);
    let frac_q7 = (x as u32).rotate_right((24 - lz) as u32) as i32 & 0x7f;
    let mut y = if lz & 1 != 0 { 32768 } else { 46214 };
    y >>= lz >> 1;
    smlawb(y, y, smulbb(213, frac_q7))
}

impl Channel {
    pub(super) fn plc_update(&mut self, params: &FrameParams) {
        if self.fs_khz != self.plc.fs_khz {
            self.plc.reset(self.frame_length);
            self.plc.fs_khz = self.fs_khz;
        }
        let nb = self.nb_subfr;
        self.prev_signal_type = self.indices.signal_type;
        let mut ltp_gain_q14 = 0i32;
        if self.indices.signal_type == TYPE_VOICED {
            let mut j = 0;
            while ((j * self.subfr_length) as i32) < params.pitch_l[nb - 1] && j != nb {
                let base = (nb - 1 - j) * LTP_ORDER;
                let temp: i32 = params.ltp_coef_q14[base..base + LTP_ORDER]
                    .iter()
                    .map(|&v| i32::from(v))
                    .sum();
                if temp > ltp_gain_q14 {
                    ltp_gain_q14 = temp;
                    self.plc
                        .ltp_coef_q14
                        .copy_from_slice(&params.ltp_coef_q14[base..base + LTP_ORDER]);
                    self.plc.pitch_l_q8 = params.pitch_l[nb - 1 - j] << 8;
                }
                j += 1;
            }
            self.plc.ltp_coef_q14 = [0; LTP_ORDER];
            self.plc.ltp_coef_q14[LTP_ORDER / 2] = ltp_gain_q14 as i16;
            if ltp_gain_q14 < V_PITCH_GAIN_START_MIN_Q14 {
                let scale_q10 = (V_PITCH_GAIN_START_MIN_Q14 << 10) / ltp_gain_q14.max(1);
                for c in &mut self.plc.ltp_coef_q14 {
                    *c = (smulbb(i32::from(*c), scale_q10) >> 10) as i16;
                }
            } else if ltp_gain_q14 > V_PITCH_GAIN_START_MAX_Q14 {
                let scale_q14 = (V_PITCH_GAIN_START_MAX_Q14 << 14) / ltp_gain_q14.max(1);
                for c in &mut self.plc.ltp_coef_q14 {
                    *c = (smulbb(i32::from(*c), scale_q14) >> 14) as i16;
                }
            }
        } else {
            self.plc.pitch_l_q8 = (self.fs_khz * 18) << 8;
            self.plc.ltp_coef_q14 = [0; LTP_ORDER];
        }
        self.plc.prev_lpc_q12 = params.pred_coef_q12[1];
        self.plc.prev_ltp_scale_q14 = params.ltp_scale_q14;
        self.plc.prev_gain_q16 = [params.gains_q16[nb - 2], params.gains_q16[nb - 1]];
        self.plc.subfr_length = self.subfr_length;
        self.plc.nb_subfr = nb;
    }

    pub(super) fn plc_conceal(&mut self, frame: &mut [i16], params: &mut FrameParams) {
        if self.fs_khz != self.plc.fs_khz {
            self.plc.reset(self.frame_length);
            self.plc.fs_khz = self.fs_khz;
        }
        let order = self.lpc_order;
        let ltp_mem = self.ltp_mem_length;
        let mut s_ltp = [0i16; 320];
        let mut s_ltp_q14 = [0i32; 320 + MAX_FRAME_LENGTH];
        let prev_gain_q10 = [
            self.plc.prev_gain_q16[0] >> 6,
            self.plc.prev_gain_q16[1] >> 6,
        ];
        if self.first_frame_after_reset {
            self.plc.prev_lpc_q12 = [0; MAX_LPC_ORDER];
        }

        let sub = self.subfr_length;
        let mut exc_buf = [0i16; 160];
        for k in 0..2 {
            for i in 0..sub {
                exc_buf[k * sub + i] = sat16(
                    smulww(
                        self.exc_q14[i + (k + self.plc.nb_subfr - 2) * sub],
                        prev_gain_q10[k],
                    ) >> 8,
                ) as i16;
            }
        }
        let (energy1, shift1) = sum_sqr_shift(&exc_buf[..sub]);
        let (energy2, shift2) = sum_sqr_shift(&exc_buf[sub..2 * sub]);
        let rand_start = if energy1 >> shift2 < energy2 >> shift1 {
            ((self.plc.nb_subfr - 1) * self.plc.subfr_length).saturating_sub(RAND_BUF_SIZE)
        } else {
            (self.plc.nb_subfr * self.plc.subfr_length).saturating_sub(RAND_BUF_SIZE)
        };
        let mut rand_buf = [0i32; RAND_BUF_SIZE];
        let available = (self.exc_q14.len() - rand_start).min(RAND_BUF_SIZE);
        rand_buf[..available].copy_from_slice(&self.exc_q14[rand_start..rand_start + available]);

        let mut b_q14 = self.plc.ltp_coef_q14;
        let mut rand_scale_q14 = self.plc.rand_scale_q14;
        let loss = self.loss_cnt.min(1) as usize;
        let harm_gain_q15 = HARM_ATT_Q15[loss];
        let mut rand_gain_q15 = if self.prev_signal_type == TYPE_VOICED {
            PLC_RAND_ATTENUATE_V_Q15[loss]
        } else {
            PLC_RAND_ATTENUATE_UV_Q15[loss]
        };
        bwexpander(&mut self.plc.prev_lpc_q12, order, BWE_COEF_Q16);
        let a_q12 = self.plc.prev_lpc_q12;
        if self.loss_cnt == 0 {
            rand_scale_q14 = 1 << 14;
            if self.prev_signal_type == TYPE_VOICED {
                for &b in &b_q14 {
                    rand_scale_q14 -= b;
                }
                rand_scale_q14 = rand_scale_q14.max(3277);
                rand_scale_q14 =
                    (smulbb(i32::from(rand_scale_q14), self.plc.prev_ltp_scale_q14) >> 14) as i16;
            } else {
                let inv_gain_q30 = lpc_inverse_pred_gain(&self.plc.prev_lpc_q12, order);
                let mut down_scale_q30 =
                    ((1i32 << 30) >> LOG2_INV_LPC_GAIN_HIGH_THRES).min(inv_gain_q30);
                down_scale_q30 = ((1i32 << 30) >> LOG2_INV_LPC_GAIN_LOW_THRES).max(down_scale_q30);
                down_scale_q30 <<= LOG2_INV_LPC_GAIN_HIGH_THRES;
                rand_gain_q15 = smulwb(down_scale_q30, rand_gain_q15) >> 14;
            }
        }
        let mut rand_seed = self.plc.rand_seed;
        let mut lag = rshift_round(self.plc.pitch_l_q8, 8);
        let mut s_ltp_buf_idx = ltp_mem;
        let idx = ltp_mem - lag as usize - order - LTP_ORDER / 2;
        lpc_analysis_filter(
            &mut s_ltp[idx..ltp_mem],
            &self.out_buf[idx..ltp_mem],
            &a_q12,
            order,
        );
        let inv_gain_q30 = inverse32_var_q(self.plc.prev_gain_q16[1], 46).min(i32::MAX >> 1);
        for i in idx + order..ltp_mem {
            s_ltp_q14[i] = smulwb(inv_gain_q30, i32::from(s_ltp[i]));
        }
        for _ in 0..self.nb_subfr {
            let first = s_ltp_buf_idx - lag as usize + LTP_ORDER / 2;
            for i in 0..self.subfr_length {
                let mut ltp_pred_q12 = 2i32;
                for (tap, &b) in b_q14.iter().enumerate() {
                    ltp_pred_q12 = smlawb(ltp_pred_q12, s_ltp_q14[first + i - tap], i32::from(b));
                }
                rand_seed = rand(rand_seed);
                let at = ((rand_seed >> 25) & RAND_BUF_MASK) as usize;
                s_ltp_q14[s_ltp_buf_idx] =
                    smlawb(ltp_pred_q12, rand_buf[at], i32::from(rand_scale_q14)) << 2;
                s_ltp_buf_idx += 1;
            }
            for b in &mut b_q14 {
                *b = (smulbb(harm_gain_q15, i32::from(*b)) >> 15) as i16;
            }
            rand_scale_q14 = (smulbb(i32::from(rand_scale_q14), rand_gain_q15) >> 15) as i16;
            self.plc.pitch_l_q8 = smlawb(
                self.plc.pitch_l_q8,
                self.plc.pitch_l_q8,
                PITCH_DRIFT_FAC_Q16,
            );
            self.plc.pitch_l_q8 = self
                .plc
                .pitch_l_q8
                .min((MAX_PITCH_LAG_MS * self.fs_khz) << 8);
            lag = rshift_round(self.plc.pitch_l_q8, 8);
        }

        let lpc_base = ltp_mem - MAX_LPC_ORDER;
        s_ltp_q14[lpc_base..lpc_base + MAX_LPC_ORDER].copy_from_slice(&self.slpc_q14_buf);
        for i in 0..self.frame_length {
            let mut pred_q10 = (order >> 1) as i32;
            for j in 0..order {
                pred_q10 = smlawb(
                    pred_q10,
                    s_ltp_q14[lpc_base + MAX_LPC_ORDER + i - 1 - j],
                    i32::from(a_q12[j]),
                );
            }
            let at = lpc_base + MAX_LPC_ORDER + i;
            s_ltp_q14[at] = add_sat32(s_ltp_q14[at], lshift_sat32(pred_q10, 4));
            frame[i] = sat16(rshift_round(smulww(s_ltp_q14[at], prev_gain_q10[1]), 8)) as i16;
        }
        let tail = lpc_base + self.frame_length;
        self.slpc_q14_buf
            .copy_from_slice(&s_ltp_q14[tail..tail + MAX_LPC_ORDER]);
        self.plc.rand_seed = rand_seed;
        self.plc.rand_scale_q14 = rand_scale_q14;
        params.pitch_l = [lag; super::MAX_NB_SUBFR];
        self.loss_cnt += 1;
    }

    /// Updates the comfort-noise model after a good unvoiced frame and, while frames are missing, adds the noise.
    pub(super) fn cng(&mut self, params: &FrameParams, frame: &mut [i16]) {
        let length = frame.len();
        let order = self.lpc_order;
        if self.fs_khz != self.cng.fs_khz {
            self.cng.reset(order);
            self.cng.fs_khz = self.fs_khz;
        }
        if self.loss_cnt == 0 && self.prev_signal_type == TYPE_NO_VOICE_ACTIVITY {
            for i in 0..order {
                let smth = i32::from(self.cng.smth_nlsf_q15[i]);
                self.cng.smth_nlsf_q15[i] = (smth
                    + smulwb(i32::from(self.prev_nlsf_q15[i]) - smth, CNG_NLSF_SMTH_Q16))
                    as i16;
            }
            let mut max_gain_q16 = 0;
            let mut subfr = 0;
            for i in 0..self.nb_subfr {
                if params.gains_q16[i] > max_gain_q16 {
                    max_gain_q16 = params.gains_q16[i];
                    subfr = i;
                }
            }
            let sub = self.subfr_length;
            self.cng
                .exc_buf_q14
                .copy_within(0..(self.nb_subfr - 1) * sub, sub);
            self.cng.exc_buf_q14[..sub]
                .copy_from_slice(&self.exc_q14[subfr * sub..(subfr + 1) * sub]);
            for i in 0..self.nb_subfr {
                self.cng.smth_gain_q16 += smulwb(
                    params.gains_q16[i] - self.cng.smth_gain_q16,
                    CNG_GAIN_SMTH_Q16,
                );
                if smulww(self.cng.smth_gain_q16, CNG_GAIN_SMTH_THRESHOLD_Q16) > params.gains_q16[i]
                {
                    self.cng.smth_gain_q16 = params.gains_q16[i];
                }
            }
        }
        if self.loss_cnt > 0 {
            let smth = self.cng.smth_gain_q16;
            let mut gain_q16 = smulww(
                i32::from(self.plc.rand_scale_q14),
                self.plc.prev_gain_q16[1],
            );
            let smulltt = |a: i32, b: i32| (a >> 16) * (b >> 16);
            if gain_q16 >= 1 << 21 || smth > 1 << 23 {
                gain_q16 = smulltt(gain_q16, gain_q16);
                gain_q16 = smulltt(smth, smth).wrapping_sub(gain_q16 << 5);
                gain_q16 = sqrt_approx(gain_q16) << 16;
            } else {
                gain_q16 = smulww(gain_q16, gain_q16);
                gain_q16 = smulww(smth, smth).wrapping_sub(gain_q16 << 5);
                gain_q16 = sqrt_approx(gain_q16) << 8;
            }
            let gain_q10 = gain_q16 >> 6;
            let mut sig = [0i32; MAX_FRAME_LENGTH + MAX_LPC_ORDER];
            let mut exc_mask = CNG_BUF_MASK_MAX;
            while exc_mask > length as i32 {
                exc_mask >>= 1;
            }
            let mut seed = self.cng.rand_seed;
            for slot in &mut sig[MAX_LPC_ORDER..MAX_LPC_ORDER + length] {
                seed = rand(seed);
                *slot = self.cng.exc_buf_q14[((seed >> 24) & exc_mask) as usize];
            }
            self.cng.rand_seed = seed;
            let mut a_q12 = [0i16; MAX_LPC_ORDER];
            nlsf2a(&mut a_q12, &self.cng.smth_nlsf_q15, order);
            sig[..MAX_LPC_ORDER].copy_from_slice(&self.cng.synth_state);
            for i in 0..length {
                let mut pred_q10 = (order >> 1) as i32;
                for j in 0..order {
                    pred_q10 = smlawb(
                        pred_q10,
                        sig[MAX_LPC_ORDER + i - 1 - j],
                        i32::from(a_q12[j]),
                    );
                }
                sig[MAX_LPC_ORDER + i] =
                    add_sat32(sig[MAX_LPC_ORDER + i], lshift_sat32(pred_q10, 4));
                let add = sat16(rshift_round(smulww(sig[MAX_LPC_ORDER + i], gain_q10), 8));
                frame[i] = sat16(i32::from(frame[i]) + add) as i16;
            }
            self.cng
                .synth_state
                .copy_from_slice(&sig[length..length + MAX_LPC_ORDER]);
        } else {
            self.cng.synth_state = [0; MAX_LPC_ORDER];
        }
    }

    /// Fades in the first good frame after concealed ones so the level does not jump.
    pub(super) fn plc_glue_frames(&mut self, frame: &mut [i16]) {
        let length = frame.len();
        if self.loss_cnt > 0 {
            (self.plc.conc_energy, self.plc.conc_energy_shift) = sum_sqr_shift(frame);
            self.plc.last_frame_lost = true;
            return;
        }
        if self.plc.last_frame_lost {
            let (mut energy, energy_shift) = sum_sqr_shift(frame);
            if energy_shift > self.plc.conc_energy_shift {
                self.plc.conc_energy >>= energy_shift - self.plc.conc_energy_shift;
            } else if energy_shift < self.plc.conc_energy_shift {
                energy >>= self.plc.conc_energy_shift - energy_shift;
            }
            if energy > self.plc.conc_energy {
                let lz = clz32(self.plc.conc_energy) - 1;
                self.plc.conc_energy <<= lz;
                energy >>= (24 - lz).max(0);
                let frac_q24 = self.plc.conc_energy / energy.max(1);
                let mut gain_q16 = sqrt_approx(frac_q24) << 4;
                let mut slope_q16 = ((1i32 << 16) - gain_q16) / length as i32;
                slope_q16 <<= 2;
                for v in frame.iter_mut() {
                    *v = smulwb(gain_q16, i32::from(*v)) as i16;
                    gain_q16 += slope_q16;
                    if gain_q16 > 1 << 16 {
                        break;
                    }
                }
            }
        }
        self.plc.last_frame_lost = false;
    }
}
