//! SILK decoder (RFC 6716 section 4.2): linear-predictive speech coding at 8, 12 or 16 kHz internal rates.
//!
//! The arithmetic is the reference decoder's fixed-point arithmetic, so the output matches libopus bit for bit.

mod fix;
mod plc;
mod resample;
mod tables;

use super::range::RangeDecoder;
use fix::*;
use resample::Resampler;
use tables::*;

const MAX_LPC_ORDER: usize = 16;
const MAX_NB_SUBFR: usize = 4;
const LTP_ORDER: usize = 5;
const MAX_FRAME_LENGTH: usize = 320;
const MAX_SUB_FRAME_LENGTH: usize = 80;
const SHELL_FRAME: usize = 16;
const NLSF_QUANT_MAX_AMPLITUDE: i32 = 4;
const N_LEVELS_QGAIN: i32 = 64;
const MIN_DELTA_GAIN_QUANT: i32 = -4;
const MAX_DELTA_GAIN_QUANT: i32 = 36;
const OFFSET: i32 = (2 * 128) / 6 + 16 * 128;
const INV_SCALE_Q16: i32 = (65536 * (((88 - 2) * 128) / 6)) / (N_LEVELS_QGAIN - 1);
const TYPE_NO_VOICE_ACTIVITY: i8 = 0;
const TYPE_VOICED: i8 = 2;
const CODE_INDEPENDENTLY: i32 = 0;
const CODE_INDEPENDENTLY_NO_LTP_SCALING: i32 = 1;
const CODE_CONDITIONALLY: i32 = 2;
const LTP_SCALES_Q14: [i32; 3] = [15565, 12288, 8192];
const MAX_LOOPS: usize = 20;
const MAX_LPC_STABILIZE_ITERATIONS: i32 = 16;
const A_LIMIT: i32 = 16_773_022;
const MIN_INV_GAIN_Q30: i32 = 107_374;
const BWE_AFTER_LOSS_Q16: i32 = 63570;

struct NlsfCodebook {
    n_vectors: usize,
    order: usize,
    quant_step_size_q16: i32,
    cb1_nlsf_q8: &'static [u8],
    cb1_wght_q9: &'static [i16],
    cb1_icdf: &'static [u8],
    pred_q8: &'static [u8],
    ec_sel: &'static [u8],
    ec_icdf: &'static [u8],
    delta_min_q15: &'static [i16],
}

static NLSF_NB_MB: NlsfCodebook = NlsfCodebook {
    n_vectors: 32,
    order: 10,
    quant_step_size_q16: 11796,
    cb1_nlsf_q8: &NLSF_NB_MB_CB1_NLSF_Q8,
    cb1_wght_q9: &NLSF_NB_MB_CB1_WGHT_Q9,
    cb1_icdf: &NLSF_NB_MB_CB1_ICDF,
    pred_q8: &NLSF_NB_MB_PRED_Q8,
    ec_sel: &NLSF_NB_MB_EC_SEL,
    ec_icdf: &NLSF_NB_MB_EC_ICDF,
    delta_min_q15: &NLSF_NB_MB_DELTA_MIN_Q15,
};

static NLSF_WB: NlsfCodebook = NlsfCodebook {
    n_vectors: 32,
    order: 16,
    quant_step_size_q16: 9830,
    cb1_nlsf_q8: &NLSF_WB_CB1_NLSF_Q8,
    cb1_wght_q9: &NLSF_WB_CB1_WGHT_Q9,
    cb1_icdf: &NLSF_WB_CB1_ICDF,
    pred_q8: &NLSF_WB_PRED_Q8,
    ec_sel: &NLSF_WB_EC_SEL,
    ec_icdf: &NLSF_WB_EC_ICDF,
    delta_min_q15: &NLSF_WB_DELTA_MIN_Q15,
};

const UNIFORM3_ICDF: [u8; 3] = [171, 85, 0];
const UNIFORM4_ICDF: [u8; 4] = [192, 128, 64, 0];
const UNIFORM5_ICDF: [u8; 5] = [205, 154, 102, 51, 0];
const UNIFORM6_ICDF: [u8; 6] = [213, 171, 128, 85, 43, 0];
const UNIFORM8_ICDF: [u8; 8] = [224, 192, 160, 128, 96, 64, 32, 0];
const LSB_ICDF: [u8; 2] = [120, 0];
const LTP_SCALE_ICDF: [u8; 3] = [128, 64, 0];
const STEREO_ONLY_CODE_MID_ICDF: [u8; 2] = [64, 0];

/// What the caller tells SILK about the packet it is decoding.
#[derive(Clone, Copy)]
pub struct Control {
    pub payload_size_ms: i32,
    pub internal_rate_hz: i32,
    pub channels_internal: usize,
    pub channels_api: usize,
    pub api_rate_hz: i32,
}

#[derive(Clone, Copy, Default)]
struct Indices {
    gains: [i8; MAX_NB_SUBFR],
    nlsf: [i8; MAX_LPC_ORDER + 1],
    lag_index: i16,
    contour_index: i8,
    signal_type: i8,
    quant_offset_type: i8,
    nlsf_interp_coef_q2: i8,
    per_index: i8,
    ltp_index: [i8; MAX_NB_SUBFR],
    ltp_scale_index: i8,
    seed: i8,
}

#[derive(Default)]
struct FrameParams {
    gains_q16: [i32; MAX_NB_SUBFR],
    pred_coef_q12: [[i16; MAX_LPC_ORDER]; 2],
    ltp_coef_q14: [i16; LTP_ORDER * MAX_NB_SUBFR],
    pitch_l: [i32; MAX_NB_SUBFR],
    ltp_scale_q14: i32,
}

struct Channel {
    prev_gain_q16: i32,
    exc_q14: [i32; MAX_FRAME_LENGTH],
    slpc_q14_buf: [i32; MAX_LPC_ORDER],
    out_buf: [i16; MAX_FRAME_LENGTH + 2 * MAX_SUB_FRAME_LENGTH],
    last_gain_index: i8,
    fs_khz: i32,
    fs_api_hz: i32,
    nb_subfr: usize,
    frame_length: usize,
    subfr_length: usize,
    ltp_mem_length: usize,
    lpc_order: usize,
    prev_nlsf_q15: [i16; MAX_LPC_ORDER],
    first_frame_after_reset: bool,
    pitch_lag_low_bits_icdf: &'static [u8],
    pitch_contour_icdf: &'static [u8],
    n_frames_decoded: usize,
    n_frames_per_packet: usize,
    ec_prev_signal_type: i8,
    ec_prev_lag_index: i16,
    vad_flags: [bool; 3],
    lbrr_flag: bool,
    lbrr_flags: [bool; 3],
    indices: Indices,
    nlsf_cb: &'static NlsfCodebook,
    resampler: Option<Resampler>,
    lag_prev: i32,
    prev_signal_type: i8,
    loss_cnt: u32,
    plc: plc::Plc,
    cng: plc::Cng,
}

impl Channel {
    fn new() -> Self {
        Self {
            prev_gain_q16: 65536,
            exc_q14: [0; MAX_FRAME_LENGTH],
            slpc_q14_buf: [0; MAX_LPC_ORDER],
            out_buf: [0; MAX_FRAME_LENGTH + 2 * MAX_SUB_FRAME_LENGTH],
            last_gain_index: 0,
            fs_khz: 0,
            fs_api_hz: 0,
            nb_subfr: 0,
            frame_length: 0,
            subfr_length: 0,
            ltp_mem_length: 0,
            lpc_order: 0,
            prev_nlsf_q15: [0; MAX_LPC_ORDER],
            first_frame_after_reset: true,
            pitch_lag_low_bits_icdf: &UNIFORM4_ICDF,
            pitch_contour_icdf: &PITCH_CONTOUR_NB_ICDF,
            n_frames_decoded: 0,
            n_frames_per_packet: 0,
            ec_prev_signal_type: 0,
            ec_prev_lag_index: 0,
            vad_flags: [false; 3],
            lbrr_flag: false,
            lbrr_flags: [false; 3],
            indices: Indices::default(),
            nlsf_cb: &NLSF_NB_MB,
            resampler: None,
            lag_prev: 0,
            prev_signal_type: 0,
            loss_cnt: 0,
            plc: plc::Plc::new(),
            cng: plc::Cng::new(),
        }
    }

    fn set_fs(&mut self, fs_khz: i32, fs_api_hz: i32) -> Option<()> {
        self.subfr_length = 5 * fs_khz as usize;
        let frame_length = self.nb_subfr * self.subfr_length;
        if self.fs_khz != fs_khz || self.fs_api_hz != fs_api_hz {
            self.resampler = Some(Resampler::new(fs_khz * 1000, fs_api_hz)?);
            self.fs_api_hz = fs_api_hz;
        }
        if self.fs_khz != fs_khz || frame_length != self.frame_length {
            self.pitch_contour_icdf = match (fs_khz == 8, self.nb_subfr == MAX_NB_SUBFR) {
                (true, true) => &PITCH_CONTOUR_NB_ICDF,
                (true, false) => &PITCH_CONTOUR_10_MS_NB_ICDF,
                (false, true) => &PITCH_CONTOUR_ICDF,
                (false, false) => &PITCH_CONTOUR_10_MS_ICDF,
            };
            if self.fs_khz != fs_khz {
                self.ltp_mem_length = 20 * fs_khz as usize;
                (self.lpc_order, self.nlsf_cb) = if fs_khz == 16 {
                    (16, &NLSF_WB)
                } else {
                    (10, &NLSF_NB_MB)
                };
                self.pitch_lag_low_bits_icdf = match fs_khz {
                    16 => &UNIFORM8_ICDF,
                    12 => &UNIFORM6_ICDF,
                    _ => &UNIFORM4_ICDF,
                };
                self.first_frame_after_reset = true;
                self.lag_prev = 100;
                self.last_gain_index = 10;
                self.ec_prev_signal_type = TYPE_NO_VOICE_ACTIVITY;
                self.out_buf = [0; MAX_FRAME_LENGTH + 2 * MAX_SUB_FRAME_LENGTH];
                self.slpc_q14_buf = [0; MAX_LPC_ORDER];
                self.prev_signal_type = TYPE_NO_VOICE_ACTIVITY;
            }
            self.fs_khz = fs_khz;
            self.frame_length = frame_length;
        }
        Some(())
    }

    fn decode_indices(
        &mut self,
        rd: &mut RangeDecoder,
        frame_index: usize,
        decode_lbrr: bool,
        cond_coding: i32,
    ) {
        let ix = if decode_lbrr || self.vad_flags[frame_index] {
            rd.icdf(&TYPE_OFFSET_VAD_ICDF, 8) as i32 + 2
        } else {
            rd.icdf(&TYPE_OFFSET_NO_VAD_ICDF, 8) as i32
        };
        let ind = &mut self.indices;
        ind.signal_type = (ix >> 1) as i8;
        ind.quant_offset_type = (ix & 1) as i8;

        if cond_coding == CODE_CONDITIONALLY {
            ind.gains[0] = rd.icdf(&DELTA_GAIN_ICDF, 8) as i8;
        } else {
            let sig = ind.signal_type as usize;
            ind.gains[0] = (rd.icdf(&GAIN_ICDF[sig * 8..sig * 8 + 8], 8) << 3) as i8;
            ind.gains[0] += rd.icdf(&UNIFORM8_ICDF, 8) as i8;
        }
        for i in 1..self.nb_subfr {
            ind.gains[i] = rd.icdf(&DELTA_GAIN_ICDF, 8) as i8;
        }

        let cb = self.nlsf_cb;
        let table = (ind.signal_type as usize >> 1) * cb.n_vectors;
        ind.nlsf[0] = rd.icdf(&cb.cb1_icdf[table..], 8) as i8;
        let mut ec_ix = [0i16; MAX_LPC_ORDER];
        let mut pred_q8 = [0u8; MAX_LPC_ORDER];
        nlsf_unpack(&mut ec_ix, &mut pred_q8, cb, ind.nlsf[0] as usize);
        for i in 0..cb.order {
            let mut v = rd.icdf(&cb.ec_icdf[ec_ix[i] as usize..], 8) as i32;
            if v == 0 {
                v -= rd.icdf(&NLSF_EXT_ICDF, 8) as i32;
            } else if v == 2 * NLSF_QUANT_MAX_AMPLITUDE {
                v += rd.icdf(&NLSF_EXT_ICDF, 8) as i32;
            }
            ind.nlsf[i + 1] = (v - NLSF_QUANT_MAX_AMPLITUDE) as i8;
        }
        ind.nlsf_interp_coef_q2 = if self.nb_subfr == MAX_NB_SUBFR {
            rd.icdf(&NLSF_INTERPOLATION_FACTOR_ICDF, 8) as i8
        } else {
            4
        };

        if ind.signal_type == TYPE_VOICED {
            let mut decode_absolute = true;
            if cond_coding == CODE_CONDITIONALLY && self.ec_prev_signal_type == TYPE_VOICED {
                let mut delta = rd.icdf(&PITCH_DELTA_ICDF, 8) as i32;
                if delta > 0 {
                    delta -= 9;
                    ind.lag_index = (i32::from(self.ec_prev_lag_index) + delta) as i16;
                    decode_absolute = false;
                }
            }
            if decode_absolute {
                ind.lag_index = (rd.icdf(&PITCH_LAG_ICDF, 8) as i32 * (self.fs_khz >> 1)) as i16;
                ind.lag_index += rd.icdf(self.pitch_lag_low_bits_icdf, 8) as i16;
            }
            self.ec_prev_lag_index = ind.lag_index;
            ind.contour_index = rd.icdf(self.pitch_contour_icdf, 8) as i8;
            ind.per_index = rd.icdf(&LTP_PER_INDEX_ICDF, 8) as i8;
            let ltp_icdf: &[u8] = match ind.per_index {
                0 => &LTP_GAIN_ICDF_0,
                1 => &LTP_GAIN_ICDF_1,
                _ => &LTP_GAIN_ICDF_2,
            };
            for k in 0..self.nb_subfr {
                ind.ltp_index[k] = rd.icdf(ltp_icdf, 8) as i8;
            }
            ind.ltp_scale_index = if cond_coding == CODE_INDEPENDENTLY {
                rd.icdf(&LTP_SCALE_ICDF, 8) as i8
            } else {
                0
            };
        }
        self.ec_prev_signal_type = ind.signal_type;
        ind.seed = rd.icdf(&UNIFORM4_ICDF, 8) as i8;
    }

    fn decode_parameters(&mut self, params: &mut FrameParams, cond_coding: i32) {
        let ind = self.indices;
        gains_dequant(
            &mut params.gains_q16,
            &ind.gains,
            &mut self.last_gain_index,
            cond_coding == CODE_CONDITIONALLY,
            self.nb_subfr,
        );

        let mut nlsf_q15 = [0i16; MAX_LPC_ORDER];
        nlsf_decode(&mut nlsf_q15, &ind.nlsf, self.nlsf_cb);
        nlsf2a(&mut params.pred_coef_q12[1], &nlsf_q15, self.lpc_order);

        let mut interp = ind.nlsf_interp_coef_q2;
        if self.first_frame_after_reset {
            interp = 4;
            self.indices.nlsf_interp_coef_q2 = 4;
        }
        if interp < 4 {
            let mut nlsf0 = [0i16; MAX_LPC_ORDER];
            for i in 0..self.lpc_order {
                let prev = i32::from(self.prev_nlsf_q15[i]);
                nlsf0[i] =
                    (prev + ((i32::from(interp) * (i32::from(nlsf_q15[i]) - prev)) >> 2)) as i16;
            }
            nlsf2a(&mut params.pred_coef_q12[0], &nlsf0, self.lpc_order);
        } else {
            params.pred_coef_q12[0] = params.pred_coef_q12[1];
        }
        self.prev_nlsf_q15 = nlsf_q15;

        if self.loss_cnt > 0 {
            for coef in &mut params.pred_coef_q12 {
                bwexpander(coef, self.lpc_order, BWE_AFTER_LOSS_Q16);
            }
        }

        if ind.signal_type == TYPE_VOICED {
            decode_pitch(
                ind.lag_index,
                ind.contour_index,
                &mut params.pitch_l,
                self.fs_khz,
                self.nb_subfr,
            );
            let (vq, _): (&[i8], usize) = match ind.per_index {
                0 => (&LTP_VQ_0, 8),
                1 => (&LTP_VQ_1, 16),
                _ => (&LTP_VQ_2, 32),
            };
            for k in 0..self.nb_subfr {
                let ix = ind.ltp_index[k] as usize;
                for i in 0..LTP_ORDER {
                    params.ltp_coef_q14[k * LTP_ORDER + i] = i16::from(vq[ix * LTP_ORDER + i]) << 7;
                }
            }
            params.ltp_scale_q14 = LTP_SCALES_Q14[ind.ltp_scale_index as usize];
        } else {
            params.pitch_l = [0; MAX_NB_SUBFR];
            params.ltp_coef_q14 = [0; LTP_ORDER * MAX_NB_SUBFR];
            self.indices.per_index = 0;
            params.ltp_scale_q14 = 0;
        }
    }

    fn decode_core(&mut self, params: &mut FrameParams, xq: &mut [i16], pulses: &[i16]) {
        let nlsf_interpolation_flag = self.indices.nlsf_interp_coef_q2 < 4;
        let ltp_mem = self.ltp_mem_length;
        let subfr = self.subfr_length;
        let order = self.lpc_order;
        let mut s_ltp = [0i16; 320];
        let mut s_ltp_q15 = [0i32; 320 + MAX_FRAME_LENGTH];
        let mut res_q14 = [0i32; MAX_SUB_FRAME_LENGTH];
        let mut s_lpc_q14 = [0i32; MAX_SUB_FRAME_LENGTH + MAX_LPC_ORDER];

        let offset_q10 = i32::from(
            QUANTIZATION_OFFSETS_Q10[(self.indices.signal_type as usize >> 1) * 2
                + self.indices.quant_offset_type as usize],
        );
        let mut rand_seed = i32::from(self.indices.seed);
        for i in 0..self.frame_length {
            rand_seed = 907_633_515i32.wrapping_add(rand_seed.wrapping_mul(196_314_165));
            let mut exc = i32::from(pulses[i]) << 14;
            if exc > 0 {
                exc -= 80 << 4;
            } else if exc < 0 {
                exc += 80 << 4;
            }
            exc += offset_q10 << 4;
            if rand_seed < 0 {
                exc = -exc;
            }
            self.exc_q14[i] = exc;
            rand_seed = rand_seed.wrapping_add(i32::from(pulses[i]));
        }

        s_lpc_q14[..MAX_LPC_ORDER].copy_from_slice(&self.slpc_q14_buf);
        let mut pexc = 0usize;
        let mut pxq = 0usize;
        let mut s_ltp_buf_idx = ltp_mem;
        let mut lag = 0i32;

        for k in 0..self.nb_subfr {
            let a_q12: [i16; MAX_LPC_ORDER] = params.pred_coef_q12[k >> 1];
            let mut signal_type = self.indices.signal_type;
            if self.loss_cnt > 0
                && self.prev_signal_type == TYPE_VOICED
                && signal_type != TYPE_VOICED
                && k < MAX_NB_SUBFR / 2
            {
                params.ltp_coef_q14[k * LTP_ORDER..(k + 1) * LTP_ORDER].fill(0);
                params.ltp_coef_q14[k * LTP_ORDER + LTP_ORDER / 2] = 1 << 12;
                signal_type = TYPE_VOICED;
                params.pitch_l[k] = self.lag_prev;
            }
            let b_q14 = &params.ltp_coef_q14[k * LTP_ORDER..(k + 1) * LTP_ORDER];
            let gain_q10 = params.gains_q16[k] >> 6;
            let mut inv_gain_q31 = inverse32_var_q(params.gains_q16[k], 47);

            let gain_adj_q16 = if params.gains_q16[k] != self.prev_gain_q16 {
                let adj = div32_var_q(self.prev_gain_q16, params.gains_q16[k], 16);
                for v in &mut s_lpc_q14[..MAX_LPC_ORDER] {
                    *v = smulww(adj, *v);
                }
                adj
            } else {
                1 << 16
            };
            self.prev_gain_q16 = params.gains_q16[k];

            if signal_type == TYPE_VOICED {
                lag = params.pitch_l[k];
                if k == 0 || (k == 2 && nlsf_interpolation_flag) {
                    let start_idx = ltp_mem - lag as usize - order - LTP_ORDER / 2;
                    if k == 2 {
                        self.out_buf[ltp_mem..ltp_mem + 2 * subfr]
                            .copy_from_slice(&xq[..2 * subfr]);
                    }
                    lpc_analysis_filter(
                        &mut s_ltp[start_idx..ltp_mem],
                        &self.out_buf
                            [start_idx + k * subfr..start_idx + k * subfr + (ltp_mem - start_idx)],
                        &a_q12,
                        order,
                    );
                    if k == 0 {
                        inv_gain_q31 = smulwb(inv_gain_q31, params.ltp_scale_q14) << 2;
                    }
                    for i in 0..(lag as usize + LTP_ORDER / 2) {
                        s_ltp_q15[s_ltp_buf_idx - i - 1] =
                            smulwb(inv_gain_q31, i32::from(s_ltp[ltp_mem - i - 1]));
                    }
                } else if gain_adj_q16 != 1 << 16 {
                    for i in 0..(lag as usize + LTP_ORDER / 2) {
                        let at = s_ltp_buf_idx - i - 1;
                        s_ltp_q15[at] = smulww(gain_adj_q16, s_ltp_q15[at]);
                    }
                }
            }

            let use_res = signal_type == TYPE_VOICED;
            if use_res {
                let first = s_ltp_buf_idx - lag as usize + LTP_ORDER / 2;
                for i in 0..subfr {
                    let mut ltp_pred_q13 = 2i32;
                    for (tap, &b) in b_q14.iter().enumerate() {
                        ltp_pred_q13 =
                            smlawb(ltp_pred_q13, s_ltp_q15[first + i - tap], i32::from(b));
                    }
                    res_q14[i] = self.exc_q14[pexc + i].wrapping_add(ltp_pred_q13 << 1);
                    s_ltp_q15[s_ltp_buf_idx] = res_q14[i] << 1;
                    s_ltp_buf_idx += 1;
                }
            }

            for i in 0..subfr {
                let mut lpc_pred_q10 = (order >> 1) as i32;
                for j in 0..order {
                    lpc_pred_q10 = smlawb(
                        lpc_pred_q10,
                        s_lpc_q14[MAX_LPC_ORDER + i - 1 - j],
                        i32::from(a_q12[j]),
                    );
                }
                let residual = if use_res {
                    res_q14[i]
                } else {
                    self.exc_q14[pexc + i]
                };
                s_lpc_q14[MAX_LPC_ORDER + i] = add_sat32(residual, lshift_sat32(lpc_pred_q10, 4));
                xq[pxq + i] = sat16(rshift_round(
                    smulww(s_lpc_q14[MAX_LPC_ORDER + i], gain_q10),
                    8,
                )) as i16;
            }

            s_lpc_q14.copy_within(subfr..subfr + MAX_LPC_ORDER, 0);
            pexc += subfr;
            pxq += subfr;
        }
        self.slpc_q14_buf
            .copy_from_slice(&s_lpc_q14[..MAX_LPC_ORDER]);
    }

    /// Decodes one frame from `rd`, or conceals it when `rd` is `None`.
    fn decode_frame(&mut self, rd: Option<&mut RangeDecoder>, out: &mut [i16], cond_coding: i32) {
        let mut params = FrameParams::default();
        let frame_length = self.frame_length;
        if let Some(rd) = rd {
            let padded = (frame_length + SHELL_FRAME - 1) & !(SHELL_FRAME - 1);
            let mut pulses = [0i16; MAX_FRAME_LENGTH + SHELL_FRAME];
            self.decode_indices(rd, self.n_frames_decoded, false, cond_coding);
            decode_pulses(
                rd,
                &mut pulses[..padded],
                self.indices.signal_type,
                self.indices.quant_offset_type,
                frame_length,
            );
            self.decode_parameters(&mut params, cond_coding);
            self.decode_core(&mut params, out, &pulses);
            self.push_history(out);
            self.plc_update(&params);
            self.loss_cnt = 0;
            self.first_frame_after_reset = false;
        } else {
            self.plc_conceal(&mut out[..frame_length], &mut params);
            self.push_history(out);
        }
        self.cng(&params, &mut out[..frame_length]);
        self.plc_glue_frames(&mut out[..frame_length]);
        self.lag_prev = params.pitch_l[self.nb_subfr - 1];
    }

    fn push_history(&mut self, out: &[i16]) {
        let mv_len = self.ltp_mem_length - self.frame_length;
        self.out_buf
            .copy_within(self.frame_length..self.frame_length + mv_len, 0);
        self.out_buf[mv_len..mv_len + self.frame_length].copy_from_slice(&out[..self.frame_length]);
    }
}

fn nlsf_unpack(ec_ix: &mut [i16], pred_q8: &mut [u8], cb: &NlsfCodebook, cb1_index: usize) {
    let sel = &cb.ec_sel[cb1_index * cb.order / 2..];
    for i in (0..cb.order).step_by(2) {
        let entry = i32::from(sel[i / 2]);
        ec_ix[i] = (((entry >> 1) & 7) * (2 * NLSF_QUANT_MAX_AMPLITUDE + 1)) as i16;
        pred_q8[i] = cb.pred_q8[i + (entry & 1) as usize * (cb.order - 1)];
        ec_ix[i + 1] = (((entry >> 5) & 7) * (2 * NLSF_QUANT_MAX_AMPLITUDE + 1)) as i16;
        pred_q8[i + 1] = cb.pred_q8[i + ((entry >> 4) & 1) as usize * (cb.order - 1) + 1];
    }
}

fn nlsf_decode(nlsf_q15: &mut [i16], indices: &[i8], cb: &NlsfCodebook) {
    let order = cb.order;
    let mut ec_ix = [0i16; MAX_LPC_ORDER];
    let mut pred_q8 = [0u8; MAX_LPC_ORDER];
    let mut res_q10 = [0i16; MAX_LPC_ORDER];
    nlsf_unpack(&mut ec_ix, &mut pred_q8, cb, indices[0] as usize);

    let mut out_q10 = 0i32;
    for i in (0..order).rev() {
        let pred_q10 = smulbb(out_q10, i32::from(pred_q8[i])) >> 8;
        out_q10 = i32::from(indices[i + 1]) << 10;
        if out_q10 > 0 {
            out_q10 -= 102;
        } else if out_q10 < 0 {
            out_q10 += 102;
        }
        out_q10 = smlawb(pred_q10, out_q10, cb.quant_step_size_q16);
        res_q10[i] = out_q10 as i16;
    }

    let base = indices[0] as usize * order;
    for i in 0..order {
        let weight = i32::from(cb.cb1_wght_q9[base + i]);
        let tmp = ((i32::from(res_q10[i]) << 14) / weight)
            .wrapping_add(i32::from(cb.cb1_nlsf_q8[base + i]) << 7);
        nlsf_q15[i] = tmp.clamp(0, 32767) as i16;
    }
    nlsf_stabilize(&mut nlsf_q15[..order], cb.delta_min_q15);
}

fn nlsf_stabilize(nlsf: &mut [i16], delta_min: &[i16]) {
    let l = nlsf.len();
    for _ in 0..MAX_LOOPS {
        let mut min_diff = i32::from(nlsf[0]) - i32::from(delta_min[0]);
        let mut at = 0;
        for i in 1..l {
            let diff = i32::from(nlsf[i]) - (i32::from(nlsf[i - 1]) + i32::from(delta_min[i]));
            if diff < min_diff {
                min_diff = diff;
                at = i;
            }
        }
        let diff = (1 << 15) - (i32::from(nlsf[l - 1]) + i32::from(delta_min[l]));
        if diff < min_diff {
            min_diff = diff;
            at = l;
        }
        if min_diff >= 0 {
            return;
        }
        if at == 0 {
            nlsf[0] = delta_min[0];
        } else if at == l {
            nlsf[l - 1] = ((1 << 15) - i32::from(delta_min[l])) as i16;
        } else {
            let mut min_center: i32 = delta_min[..at].iter().map(|&v| i32::from(v)).sum();
            min_center += i32::from(delta_min[at]) >> 1;
            let mut max_center = 1i32 << 15;
            for &v in &delta_min[at + 1..=l] {
                max_center -= i32::from(v);
            }
            max_center -= i32::from(delta_min[at]) >> 1;
            let sum = i32::from(nlsf[at - 1]) + i32::from(nlsf[at]);
            let center = rshift_round(sum, 1).clamp(min_center, max_center);
            nlsf[at - 1] = (center - (i32::from(delta_min[at]) >> 1)) as i16;
            nlsf[at] = (i32::from(nlsf[at - 1]) + i32::from(delta_min[at])) as i16;
        }
    }
    nlsf.sort_unstable();
    nlsf[0] = nlsf[0].max(delta_min[0]);
    for i in 1..l {
        let floor = (i32::from(nlsf[i - 1]) + i32::from(delta_min[i])).clamp(-32768, 32767);
        nlsf[i] = i32::from(nlsf[i]).max(floor) as i16;
    }
    nlsf[l - 1] = i32::from(nlsf[l - 1]).min((1 << 15) - i32::from(delta_min[l])) as i16;
    for i in (0..l - 1).rev() {
        nlsf[i] =
            i32::from(nlsf[i]).min(i32::from(nlsf[i + 1]) - i32::from(delta_min[i + 1])) as i16;
    }
}

fn gains_dequant(
    gain_q16: &mut [i32],
    ind: &[i8],
    prev_ind: &mut i8,
    conditional: bool,
    nb_subfr: usize,
) {
    for k in 0..nb_subfr {
        let mut prev = i32::from(*prev_ind);
        if k == 0 && !conditional {
            prev = i32::from(ind[k]).max(prev - 16);
        } else {
            let ind_tmp = i32::from(ind[k]) + MIN_DELTA_GAIN_QUANT;
            let threshold = 2 * MAX_DELTA_GAIN_QUANT - N_LEVELS_QGAIN + prev;
            if ind_tmp > threshold {
                prev += (ind_tmp << 1) - threshold;
            } else {
                prev += ind_tmp;
            }
        }
        prev = prev.clamp(0, N_LEVELS_QGAIN - 1);
        *prev_ind = prev as i8;
        gain_q16[k] = log2lin((smulwb(INV_SCALE_Q16, prev) + OFFSET).min(3967));
    }
}

fn decode_pitch(
    lag_index: i16,
    contour_index: i8,
    pitch_lags: &mut [i32],
    fs_khz: i32,
    nb_subfr: usize,
) {
    let (table, size): (&[i8], usize) = match (fs_khz == 8, nb_subfr == MAX_NB_SUBFR) {
        (true, true) => (&CB_LAGS_STAGE2, 11),
        (true, false) => (&CB_LAGS_STAGE2_10_MS, 3),
        (false, true) => (&CB_LAGS_STAGE3, 34),
        (false, false) => (&CB_LAGS_STAGE3_10_MS, 12),
    };
    let min_lag = 2 * fs_khz;
    let max_lag = 18 * fs_khz;
    let lag = min_lag + i32::from(lag_index);
    for k in 0..nb_subfr {
        let delta = i32::from(table[k * size + contour_index as usize]);
        pitch_lags[k] = (lag + delta).clamp(min_lag, max_lag);
    }
}

fn decode_pulses(
    rd: &mut RangeDecoder,
    pulses: &mut [i16],
    signal_type: i8,
    quant_offset_type: i8,
    frame_length: usize,
) {
    const MAX_PULSES: usize = 16;
    const N_RATE_LEVELS: usize = 10;
    let rate_level = rd.icdf(&RATE_LEVELS_ICDF[(signal_type as usize >> 1) * 9..], 8);
    let mut iter = frame_length >> 4;
    if iter * SHELL_FRAME < frame_length {
        iter += 1;
    }
    let mut sum_pulses = [0usize; MAX_FRAME_LENGTH / SHELL_FRAME];
    let mut n_lshifts = [0usize; MAX_FRAME_LENGTH / SHELL_FRAME];
    let cdf = &PULSES_PER_BLOCK_ICDF[rate_level * 18..];
    for i in 0..iter {
        sum_pulses[i] = rd.icdf(cdf, 8);
        while sum_pulses[i] == MAX_PULSES + 1 {
            n_lshifts[i] += 1;
            let last = (N_RATE_LEVELS - 1) * 18 + usize::from(n_lshifts[i] == 10);
            sum_pulses[i] = rd.icdf(&PULSES_PER_BLOCK_ICDF[last..], 8);
        }
    }
    for i in 0..iter {
        let block = &mut pulses[i * SHELL_FRAME..(i + 1) * SHELL_FRAME];
        if sum_pulses[i] > 0 {
            shell_decoder(block, rd, sum_pulses[i]);
        } else {
            block.fill(0);
        }
    }
    for i in 0..iter {
        if n_lshifts[i] > 0 {
            let nls = n_lshifts[i];
            for p in &mut pulses[i * SHELL_FRAME..(i + 1) * SHELL_FRAME] {
                let mut abs_q = i32::from(*p);
                for _ in 0..nls {
                    abs_q <<= 1;
                    abs_q += rd.icdf(&LSB_ICDF, 8) as i32;
                }
                *p = abs_q as i16;
            }
            sum_pulses[i] |= nls << 5;
        }
    }
    decode_signs(
        rd,
        pulses,
        frame_length,
        signal_type,
        quant_offset_type,
        &sum_pulses,
    );
}

fn shell_decoder(pulses0: &mut [i16], rd: &mut RangeDecoder, pulses4: usize) {
    fn split(rd: &mut RangeDecoder, p: i16, table: &[u8]) -> (i16, i16) {
        if p > 0 {
            let offset = usize::from(SHELL_CODE_TABLE_OFFSETS[p as usize]);
            let c1 = rd.icdf(&table[offset..], 8) as i16;
            (c1, p - c1)
        } else {
            (0, 0)
        }
    }
    let t0 = &SHELL_CODE_TABLE0[..];
    let t1 = &SHELL_CODE_TABLE1[..];
    let t2 = &SHELL_CODE_TABLE2[..];
    let t3 = &SHELL_CODE_TABLE3[..];
    let mut p3 = [0i16; 2];
    let mut p2 = [0i16; 4];
    let mut p1 = [0i16; 8];
    (p3[0], p3[1]) = split(rd, pulses4 as i16, t3);
    (p2[0], p2[1]) = split(rd, p3[0], t2);
    (p1[0], p1[1]) = split(rd, p2[0], t1);
    (pulses0[0], pulses0[1]) = split(rd, p1[0], t0);
    (pulses0[2], pulses0[3]) = split(rd, p1[1], t0);
    (p1[2], p1[3]) = split(rd, p2[1], t1);
    (pulses0[4], pulses0[5]) = split(rd, p1[2], t0);
    (pulses0[6], pulses0[7]) = split(rd, p1[3], t0);
    (p2[2], p2[3]) = split(rd, p3[1], t2);
    (p1[4], p1[5]) = split(rd, p2[2], t1);
    (pulses0[8], pulses0[9]) = split(rd, p1[4], t0);
    (pulses0[10], pulses0[11]) = split(rd, p1[5], t0);
    (p1[6], p1[7]) = split(rd, p2[3], t1);
    (pulses0[12], pulses0[13]) = split(rd, p1[6], t0);
    (pulses0[14], pulses0[15]) = split(rd, p1[7], t0);
}

fn decode_signs(
    rd: &mut RangeDecoder,
    pulses: &mut [i16],
    length: usize,
    signal_type: i8,
    quant_offset_type: i8,
    sum_pulses: &[usize],
) {
    let base = 7 * ((quant_offset_type as usize) + ((signal_type as usize) << 1));
    let blocks = (length + SHELL_FRAME / 2) >> 4;
    for i in 0..blocks {
        let p = sum_pulses[i];
        if p > 0 {
            let icdf = [SIGN_ICDF[base + (p & 0x1F).min(6)], 0];
            for q in &mut pulses[i * SHELL_FRAME..(i + 1) * SHELL_FRAME] {
                if *q > 0 {
                    *q = q.wrapping_mul((rd.icdf(&icdf, 8) as i16) * 2 - 1);
                }
            }
        }
    }
}

fn lpc_analysis_filter(out: &mut [i16], input: &[i16], b: &[i16], d: usize) {
    let len = out.len();
    for ix in d..len {
        let mut sum = 0i32;
        for (j, &coef) in b[..d].iter().enumerate() {
            sum = sum.wrapping_add(i32::from(input[ix - 1 - j]) * i32::from(coef));
        }
        let residual = (i32::from(input[ix]) << 12).wrapping_sub(sum);
        out[ix] = sat16(rshift_round(residual, 12)) as i16;
    }
    out[..d].fill(0);
}

fn nlsf2a(a_q12: &mut [i16], nlsf: &[i16], d: usize) {
    const QA: u32 = 16;
    const ORDERING16: [usize; 16] = [0, 15, 8, 7, 4, 11, 12, 3, 2, 13, 10, 5, 6, 9, 14, 1];
    const ORDERING10: [usize; 10] = [0, 9, 6, 3, 4, 5, 8, 1, 2, 7];
    let ordering: &[usize] = if d == 16 { &ORDERING16 } else { &ORDERING10 };
    let mut cos_lsf_qa = [0i32; MAX_LPC_ORDER];
    for k in 0..d {
        let f_int = (nlsf[k] >> 8) as usize;
        let f_frac = i32::from(nlsf[k]) - ((f_int as i32) << 8);
        let cos_val = i32::from(LSF_COS_TAB_Q12[f_int]);
        let delta = i32::from(LSF_COS_TAB_Q12[f_int + 1]) - cos_val;
        cos_lsf_qa[ordering[k]] = rshift_round((cos_val << 8) + delta * f_frac, 20 - QA);
    }
    let dd = d >> 1;
    let mut p = [0i32; MAX_LPC_ORDER / 2 + 1];
    let mut q = [0i32; MAX_LPC_ORDER / 2 + 1];
    nlsf2a_find_poly(&mut p, &cos_lsf_qa[0..], dd);
    nlsf2a_find_poly(&mut q, &cos_lsf_qa[1..], dd);
    let mut a32_qa1 = [0i32; MAX_LPC_ORDER];
    for k in 0..dd {
        let ptmp = p[k + 1].wrapping_add(p[k]);
        let qtmp = q[k + 1].wrapping_sub(q[k]);
        a32_qa1[k] = (-qtmp).wrapping_sub(ptmp);
        a32_qa1[d - k - 1] = qtmp.wrapping_sub(ptmp);
    }
    lpc_fit(a_q12, &mut a32_qa1, 12, QA as i32 + 1, d);
    let mut i = 0;
    while lpc_inverse_pred_gain(a_q12, d) == 0 && i < MAX_LPC_STABILIZE_ITERATIONS {
        bwexpander_32(&mut a32_qa1, d, 65536 - (2 << i));
        for k in 0..d {
            a_q12[k] = rshift_round(a32_qa1[k], QA + 1 - 12) as i16;
        }
        i += 1;
    }
}

fn nlsf2a_find_poly(out: &mut [i32], c_lsf: &[i32], dd: usize) {
    const QA: u32 = 16;
    out[0] = 1 << QA;
    out[1] = -c_lsf[0];
    for k in 1..dd {
        let ftmp = c_lsf[2 * k];
        out[k + 1] = (out[k - 1] << 1)
            .wrapping_sub(rshift_round64(i64::from(ftmp) * i64::from(out[k]), QA) as i32);
        for n in (2..=k).rev() {
            out[n] = out[n]
                .wrapping_add(out[n - 2])
                .wrapping_sub(rshift_round64(i64::from(ftmp) * i64::from(out[n - 1]), QA) as i32);
        }
        out[1] = out[1].wrapping_sub(ftmp);
    }
}

fn bwexpander(ar: &mut [i16], d: usize, chirp_q16: i32) {
    let mut chirp = chirp_q16;
    let chirp_minus_one = chirp_q16 - 65536;
    for v in &mut ar[..d - 1] {
        *v = rshift_round(chirp.wrapping_mul(i32::from(*v)), 16) as i16;
        chirp = chirp.wrapping_add(rshift_round(chirp.wrapping_mul(chirp_minus_one), 16));
    }
    ar[d - 1] = rshift_round(chirp.wrapping_mul(i32::from(ar[d - 1])), 16) as i16;
}

fn bwexpander_32(ar: &mut [i32], d: usize, chirp_q16: i32) {
    let mut chirp = chirp_q16;
    let chirp_minus_one = chirp_q16 - 65536;
    for v in &mut ar[..d - 1] {
        *v = smulww(chirp, *v);
        chirp = chirp.wrapping_add(rshift_round(chirp.wrapping_mul(chirp_minus_one), 16));
    }
    ar[d - 1] = smulww(chirp, ar[d - 1]);
}

fn lpc_fit(a_qout: &mut [i16], a_qin: &mut [i32], qout: i32, qin: i32, d: usize) {
    let shift = (qin - qout) as u32;
    let mut i = 0;
    while i < 10 {
        let mut maxabs = 0i32;
        let mut idx = 0usize;
        for k in 0..d {
            let absval = abs32(a_qin[k]);
            if absval > maxabs {
                maxabs = absval;
                idx = k;
            }
        }
        maxabs = rshift_round(maxabs, shift);
        if maxabs > i32::from(i16::MAX) {
            maxabs = maxabs.min(163_838);
            let chirp_q16 = 0x0000_FFBE
                - (((maxabs - i32::from(i16::MAX)) << 14) / ((maxabs * (idx as i32 + 1)) >> 2));
            bwexpander_32(a_qin, d, chirp_q16);
        } else {
            break;
        }
        i += 1;
    }
    if i == 10 {
        for k in 0..d {
            a_qout[k] = sat16(rshift_round(a_qin[k], shift)) as i16;
            a_qin[k] = i32::from(a_qout[k]) << shift;
        }
    } else {
        for k in 0..d {
            a_qout[k] = rshift_round(a_qin[k], shift) as i16;
        }
    }
}

fn lpc_inverse_pred_gain(a_q12: &[i16], order: usize) -> i32 {
    const QA: u32 = 24;
    let mut a_qa = [0i32; MAX_LPC_ORDER];
    let mut dc_resp = 0i32;
    for k in 0..order {
        dc_resp += i32::from(a_q12[k]);
        a_qa[k] = i32::from(a_q12[k]) << (QA - 12);
    }
    if dc_resp >= 4096 {
        return 0;
    }
    lpc_inverse_pred_gain_qa(&mut a_qa, order)
}

fn mul32_frac_q(a: i32, b: i32, q: u32) -> i32 {
    rshift_round64(i64::from(a) * i64::from(b), q) as i32
}

fn lpc_inverse_pred_gain_qa(a_qa: &mut [i32; MAX_LPC_ORDER], order: usize) -> i32 {
    const QA: u32 = 24;
    let mut inv_gain_q30 = 1i32 << 30;
    for k in (1..order).rev() {
        if a_qa[k] > A_LIMIT || a_qa[k] < -A_LIMIT {
            return 0;
        }
        let rc_q31 = -(a_qa[k] << (31 - QA));
        let rc_mult1_q30 = (1i32 << 30).wrapping_sub(smmul(rc_q31, rc_q31));
        inv_gain_q30 = smmul(inv_gain_q30, rc_mult1_q30) << 2;
        if inv_gain_q30 < MIN_INV_GAIN_Q30 {
            return 0;
        }
        let mult2q = 32 - clz32(abs32(rc_mult1_q30));
        let rc_mult2 = inverse32_var_q(rc_mult1_q30, mult2q + 30);
        for n in 0..(k + 1) >> 1 {
            let tmp1 = a_qa[n];
            let tmp2 = a_qa[k - n - 1];
            let t = rshift_round64(
                i64::from(sub_sat32(tmp1, mul32_frac_q(tmp2, rc_q31, 31))) * i64::from(rc_mult2),
                mult2q as u32,
            );
            if t > i64::from(i32::MAX) || t < i64::from(i32::MIN) {
                return 0;
            }
            a_qa[n] = t as i32;
            let t = rshift_round64(
                i64::from(sub_sat32(tmp2, mul32_frac_q(tmp1, rc_q31, 31))) * i64::from(rc_mult2),
                mult2q as u32,
            );
            if t > i64::from(i32::MAX) || t < i64::from(i32::MIN) {
                return 0;
            }
            a_qa[k - n - 1] = t as i32;
        }
    }
    if a_qa[0] > A_LIMIT || a_qa[0] < -A_LIMIT {
        return 0;
    }
    let rc_q31 = -(a_qa[0] << (31 - QA));
    let rc_mult1_q30 = (1i32 << 30).wrapping_sub(smmul(rc_q31, rc_q31));
    inv_gain_q30 = smmul(inv_gain_q30, rc_mult1_q30) << 2;
    if inv_gain_q30 < MIN_INV_GAIN_Q30 {
        return 0;
    }
    inv_gain_q30
}

fn stereo_decode_pred(rd: &mut RangeDecoder) -> [i32; 2] {
    let mut ix = [[0usize; 3]; 2];
    let n = rd.icdf(&STEREO_PRED_JOINT_ICDF, 8);
    ix[0][2] = n / 5;
    ix[1][2] = n - 5 * ix[0][2];
    for pair in &mut ix {
        pair[0] = rd.icdf(&UNIFORM3_ICDF, 8);
        pair[1] = rd.icdf(&UNIFORM5_ICDF, 8);
    }
    let mut pred_q13 = [0i32; 2];
    for n in 0..2 {
        ix[n][0] += 3 * ix[n][2];
        let low_q13 = i32::from(STEREO_PRED_QUANT_Q13[ix[n][0]]);
        let step_q13 = smulwb(
            i32::from(STEREO_PRED_QUANT_Q13[ix[n][0] + 1]) - low_q13,
            6554,
        );
        pred_q13[n] = smlabb(low_q13, step_q13, 2 * ix[n][1] as i32 + 1);
    }
    pred_q13[0] -= pred_q13[1];
    pred_q13
}

pub struct Decoder {
    channels: [Channel; 2],
    pred_prev_q13: [i16; 2],
    s_mid: [i16; 2],
    s_side: [i16; 2],
    channels_api: usize,
    channels_internal: usize,
    prev_decode_only_middle: bool,
}

impl Default for Decoder {
    fn default() -> Self {
        Self::new()
    }
}

impl Decoder {
    pub fn new() -> Self {
        Self {
            channels: [Channel::new(), Channel::new()],
            pred_prev_q13: [0; 2],
            s_mid: [0; 2],
            s_side: [0; 2],
            channels_api: 0,
            channels_internal: 0,
            prev_decode_only_middle: false,
        }
    }

    /// Decodes one SILK frame (10 or 20 ms) of the packet, appending interleaved samples at the API rate to `out`.
    /// Returns `None` when the control values are not valid for SILK.
    pub fn decode(
        &mut self,
        ctl: &Control,
        mut rd: Option<&mut RangeDecoder>,
        new_packet: bool,
        out: &mut Vec<i16>,
    ) -> Option<usize> {
        let lost = rd.is_none();
        let internal = ctl.channels_internal;
        if new_packet {
            for ch in &mut self.channels[..internal] {
                ch.n_frames_decoded = 0;
            }
        }
        if internal > self.channels_internal {
            self.channels[1] = Channel::new();
        }
        let stereo_to_mono = internal == 1
            && self.channels_internal == 2
            && ctl.internal_rate_hz == 1000 * self.channels[0].fs_khz;

        if self.channels[0].n_frames_decoded == 0 {
            for ch in &mut self.channels[..internal] {
                (ch.n_frames_per_packet, ch.nb_subfr) = match ctl.payload_size_ms {
                    0 | 10 => (1, 2),
                    20 => (1, 4),
                    40 => (2, 4),
                    60 => (3, 4),
                    _ => return None,
                };
                let fs_khz = (ctl.internal_rate_hz >> 10) + 1;
                if !matches!(fs_khz, 8 | 12 | 16) {
                    return None;
                }
                ch.set_fs(fs_khz, ctl.api_rate_hz)?;
            }
        }
        if ctl.channels_api == 2
            && internal == 2
            && (self.channels_api == 1 || self.channels_internal == 1)
        {
            self.pred_prev_q13 = [0; 2];
            self.s_side = [0; 2];
            self.channels[1].resampler = self.channels[0].resampler.clone();
        }
        self.channels_api = ctl.channels_api;
        self.channels_internal = internal;

        let mut decode_only_middle = false;
        let mut ms_pred_q13 = [0i32; 2];
        if let (Some(rd), true) = (rd.as_deref_mut(), self.channels[0].n_frames_decoded == 0) {
            for ch in &mut self.channels[..internal] {
                for i in 0..ch.n_frames_per_packet {
                    ch.vad_flags[i] = rd.bit_logp(1);
                }
                ch.lbrr_flag = rd.bit_logp(1);
            }
            for ch in &mut self.channels[..internal] {
                ch.lbrr_flags = [false; 3];
                if ch.lbrr_flag {
                    if ch.n_frames_per_packet == 1 {
                        ch.lbrr_flags[0] = true;
                    } else {
                        let icdf: &[u8] = if ch.n_frames_per_packet == 2 {
                            &LBRR_FLAGS_2_ICDF
                        } else {
                            &LBRR_FLAGS_3_ICDF
                        };
                        let symbol = rd.icdf(icdf, 8) + 1;
                        for i in 0..ch.n_frames_per_packet {
                            ch.lbrr_flags[i] = (symbol >> i) & 1 == 1;
                        }
                    }
                }
            }
            for i in 0..self.channels[0].n_frames_per_packet {
                for n in 0..internal {
                    if !self.channels[n].lbrr_flags[i] {
                        continue;
                    }
                    if internal == 2 && n == 0 {
                        ms_pred_q13 = stereo_decode_pred(rd);
                        if !self.channels[1].lbrr_flags[i] {
                            decode_only_middle = rd.icdf(&STEREO_ONLY_CODE_MID_ICDF, 8) == 1;
                        }
                    }
                    let cond = if i > 0 && self.channels[n].lbrr_flags[i - 1] {
                        CODE_CONDITIONALLY
                    } else {
                        CODE_INDEPENDENTLY
                    };
                    let ch = &mut self.channels[n];
                    ch.decode_indices(rd, i, true, cond);
                    let mut pulses = [0i16; MAX_FRAME_LENGTH + SHELL_FRAME];
                    let padded = (ch.frame_length + SHELL_FRAME - 1) & !(SHELL_FRAME - 1);
                    decode_pulses(
                        rd,
                        &mut pulses[..padded],
                        ch.indices.signal_type,
                        ch.indices.quant_offset_type,
                        ch.frame_length,
                    );
                }
            }
        }

        if internal == 2 {
            if let Some(rd) = rd.as_deref_mut() {
                ms_pred_q13 = stereo_decode_pred(rd);
                let frame = self.channels[0].n_frames_decoded;
                decode_only_middle = !self.channels[1].vad_flags[frame]
                    && rd.icdf(&STEREO_ONLY_CODE_MID_ICDF, 8) == 1;
            } else {
                ms_pred_q13 = self.pred_prev_q13.map(i32::from);
            }
        }

        if internal == 2 && !decode_only_middle && self.prev_decode_only_middle {
            let ch = &mut self.channels[1];
            ch.out_buf = [0; MAX_FRAME_LENGTH + 2 * MAX_SUB_FRAME_LENGTH];
            ch.slpc_q14_buf = [0; MAX_LPC_ORDER];
            ch.lag_prev = 100;
            ch.last_gain_index = 10;
            ch.prev_signal_type = TYPE_NO_VOICE_ACTIVITY;
            ch.first_frame_after_reset = true;
        }

        let frame_length = self.channels[0].frame_length;
        let has_side = !decode_only_middle;
        let mut tmp = [[0i16; MAX_FRAME_LENGTH + 2]; 2];
        for n in 0..internal {
            if n == 0 || has_side {
                let frame_index = self.channels[0].n_frames_decoded as i32 - n as i32;
                let cond = if frame_index <= 0 {
                    CODE_INDEPENDENTLY
                } else if n > 0 && self.prev_decode_only_middle {
                    CODE_INDEPENDENTLY_NO_LTP_SCALING
                } else {
                    CODE_CONDITIONALLY
                };
                self.channels[n].decode_frame(rd.as_deref_mut(), &mut tmp[n][2..], cond);
            }
            self.channels[n].n_frames_decoded += 1;
        }

        if ctl.channels_api == 2 && internal == 2 {
            let [x1, x2] = &mut tmp;
            self.ms_to_lr(x1, x2, ms_pred_q13, self.channels[0].fs_khz, frame_length);
        } else {
            tmp[0][..2].copy_from_slice(&self.s_mid);
            self.s_mid
                .copy_from_slice(&tmp[0][frame_length..frame_length + 2]);
        }

        let n_out =
            frame_length * ctl.api_rate_hz as usize / (self.channels[0].fs_khz as usize * 1000);
        let start = out.len();
        out.resize(start + n_out * ctl.channels_api, 0);
        let mut mono = [0i16; 960];
        for n in 0..ctl.channels_api.min(internal) {
            let resampler = self.channels[n].resampler.as_mut()?;
            if ctl.channels_api == 2 {
                resampler.process(&mut mono[..n_out], &tmp[n][1..1 + frame_length]);
                for i in 0..n_out {
                    out[start + n + 2 * i] = mono[i];
                }
            } else {
                resampler.process(&mut out[start..], &tmp[n][1..1 + frame_length]);
            }
        }
        if ctl.channels_api == 2 && internal == 1 {
            if stereo_to_mono {
                let resampler = self.channels[1].resampler.as_mut()?;
                resampler.process(&mut mono[..n_out], &tmp[0][1..1 + frame_length]);
                for i in 0..n_out {
                    out[start + 1 + 2 * i] = mono[i];
                }
            } else {
                for i in 0..n_out {
                    out[start + 1 + 2 * i] = out[start + 2 * i];
                }
            }
        }
        if lost {
            for ch in &mut self.channels[..internal] {
                ch.last_gain_index = 10;
            }
        } else {
            self.prev_decode_only_middle = decode_only_middle;
        }
        Some(n_out)
    }

    fn ms_to_lr(
        &mut self,
        x1: &mut [i16],
        x2: &mut [i16],
        pred_q13: [i32; 2],
        fs_khz: i32,
        frame_length: usize,
    ) {
        x1[..2].copy_from_slice(&self.s_mid);
        x2[..2].copy_from_slice(&self.s_side);
        self.s_mid
            .copy_from_slice(&x1[frame_length..frame_length + 2]);
        self.s_side
            .copy_from_slice(&x2[frame_length..frame_length + 2]);

        let mut pred0_q13 = i32::from(self.pred_prev_q13[0]);
        let mut pred1_q13 = i32::from(self.pred_prev_q13[1]);
        let interp_len = 8 * fs_khz as usize;
        let denom_q16 = (1i32 << 16) / (interp_len as i32);
        let delta0_q13 = rshift_round(
            smulbb(pred_q13[0] - i32::from(self.pred_prev_q13[0]), denom_q16),
            16,
        );
        let delta1_q13 = rshift_round(
            smulbb(pred_q13[1] - i32::from(self.pred_prev_q13[1]), denom_q16),
            16,
        );
        let mix = |x1: &[i16], x2: &mut [i16], n: usize, p0: i32, p1: i32| {
            let sum = (i32::from(x1[n]) + i32::from(x1[n + 2]) + (i32::from(x1[n + 1]) << 1)) << 9;
            let sum = smlawb(i32::from(x2[n + 1]) << 8, sum, p0);
            let sum = smlawb(sum, i32::from(x1[n + 1]) << 11, p1);
            x2[n + 1] = sat16(rshift_round(sum, 8)) as i16;
        };
        for n in 0..interp_len {
            pred0_q13 += delta0_q13;
            pred1_q13 += delta1_q13;
            mix(x1, x2, n, pred0_q13, pred1_q13);
        }
        for n in interp_len..frame_length {
            mix(x1, x2, n, pred_q13[0], pred_q13[1]);
        }
        self.pred_prev_q13 = [pred_q13[0] as i16, pred_q13[1] as i16];
        for n in 0..frame_length {
            let sum = i32::from(x1[n + 1]) + i32::from(x2[n + 1]);
            let diff = i32::from(x1[n + 1]) - i32::from(x2[n + 1]);
            x1[n + 1] = sat16(sum) as i16;
            x2[n + 1] = sat16(diff) as i16;
        }
    }
}
