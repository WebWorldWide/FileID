//! SILK's decoder-side resampler from the internal 8, 12 or 16 kHz rate to the output rate.

use super::fix::{rshift_round, sat16, smlabb, smlawb, smulbb, smulwb, smulww};
use super::tables::RESAMPLER_FRAC_FIR_12;

const ORDER_FIR_12: usize = 8;
const MAX_BATCH_SIZE_MS: i32 = 10;
const UP2_HQ_0: [i32; 3] = [1746, 14986, 39083 - 65536];
const UP2_HQ_1: [i32; 3] = [6854, 25769, 55542 - 65536];

#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    Copy,
    Up2Hq,
    IirFir,
}

#[derive(Clone)]
pub struct Resampler {
    s_iir: [i32; 6],
    s_fir: [i16; ORDER_FIR_12],
    delay_buf: [i16; 96],
    mode: Mode,
    batch_size: usize,
    inv_ratio_q16: i32,
    fs_in_khz: usize,
    fs_out_khz: usize,
    input_delay: usize,
}

fn rate_id(hz: i32) -> usize {
    match hz {
        8000 => 0,
        12000 => 1,
        16000 => 2,
        24000 => 3,
        _ => 4,
    }
}

impl Resampler {
    pub fn new(fs_in: i32, fs_out: i32) -> Option<Self> {
        const DELAY_DEC: [[usize; 5]; 3] = [[4, 0, 2, 0, 0], [0, 9, 4, 7, 4], [0, 3, 12, 7, 7]];
        if !matches!(fs_in, 8000 | 12000 | 16000)
            || !matches!(fs_out, 8000 | 12000 | 16000 | 24000 | 48000)
        {
            return None;
        }
        let mut up2x = 0;
        let mode = if fs_out > fs_in {
            if fs_out == fs_in * 2 {
                Mode::Up2Hq
            } else {
                up2x = 1;
                Mode::IirFir
            }
        } else if fs_out < fs_in {
            return None;
        } else {
            Mode::Copy
        };
        let mut inv_ratio_q16 = ((fs_in << (14 + up2x)) / fs_out) << 2;
        while smulww(inv_ratio_q16, fs_out) < (fs_in << up2x) {
            inv_ratio_q16 += 1;
        }
        Some(Self {
            s_iir: [0; 6],
            s_fir: [0; ORDER_FIR_12],
            delay_buf: [0; 96],
            mode,
            batch_size: (fs_in / 1000 * MAX_BATCH_SIZE_MS) as usize,
            inv_ratio_q16,
            fs_in_khz: (fs_in / 1000) as usize,
            fs_out_khz: (fs_out / 1000) as usize,
            input_delay: DELAY_DEC[rate_id(fs_in)][rate_id(fs_out)],
        })
    }

    /// `input` holds at least one millisecond of samples; `out` receives `input.len()` scaled by the rate ratio.
    pub fn process(&mut self, out: &mut [i16], input: &[i16]) {
        let in_len = input.len();
        let n_samples = self.fs_in_khz - self.input_delay;
        self.delay_buf[self.input_delay..self.fs_in_khz].copy_from_slice(&input[..n_samples]);
        let (first, rest) = out.split_at_mut(self.fs_out_khz);
        let delayed = self.delay_buf;
        match self.mode {
            Mode::Up2Hq => {
                up2_hq(&mut self.s_iir, first, &delayed[..self.fs_in_khz]);
                up2_hq(
                    &mut self.s_iir,
                    rest,
                    &input[n_samples..in_len - self.input_delay],
                );
            }
            Mode::IirFir => {
                self.iir_fir(first, &delayed[..self.fs_in_khz]);
                self.iir_fir(rest, &input[n_samples..in_len - self.input_delay]);
            }
            Mode::Copy => {
                first.copy_from_slice(&delayed[..self.fs_in_khz]);
                rest[..in_len - self.fs_in_khz]
                    .copy_from_slice(&input[n_samples..in_len - self.input_delay]);
            }
        }
        self.delay_buf[..self.input_delay].copy_from_slice(&input[in_len - self.input_delay..]);
    }

    fn iir_fir(&mut self, out: &mut [i16], mut input: &[i16]) {
        let mut buf = [0i16; 2 * 160 + ORDER_FIR_12];
        buf[..ORDER_FIR_12].copy_from_slice(&self.s_fir);
        let mut written = 0;
        let mut n_in;
        loop {
            n_in = input.len().min(self.batch_size);
            up2_hq(
                &mut self.s_iir,
                &mut buf[ORDER_FIR_12..ORDER_FIR_12 + 2 * n_in],
                &input[..n_in],
            );
            let max_index_q16 = (n_in as i32) << 17;
            let mut index_q16 = 0i32;
            while index_q16 < max_index_q16 {
                let table_index = smulwb(index_q16 & 0xFFFF, 12) as usize;
                let p = &buf[(index_q16 >> 16) as usize..];
                let a = &RESAMPLER_FRAC_FIR_12[table_index * 4..table_index * 4 + 4];
                let b = &RESAMPLER_FRAC_FIR_12[(11 - table_index) * 4..(11 - table_index) * 4 + 4];
                let mut res = smulbb(i32::from(p[0]), i32::from(a[0]));
                res = smlabb(res, i32::from(p[1]), i32::from(a[1]));
                res = smlabb(res, i32::from(p[2]), i32::from(a[2]));
                res = smlabb(res, i32::from(p[3]), i32::from(a[3]));
                res = smlabb(res, i32::from(p[4]), i32::from(b[3]));
                res = smlabb(res, i32::from(p[5]), i32::from(b[2]));
                res = smlabb(res, i32::from(p[6]), i32::from(b[1]));
                res = smlabb(res, i32::from(p[7]), i32::from(b[0]));
                out[written] = sat16(rshift_round(res, 15)) as i16;
                written += 1;
                index_q16 = index_q16.wrapping_add(self.inv_ratio_q16);
            }
            input = &input[n_in..];
            if input.is_empty() {
                break;
            }
            buf.copy_within(n_in * 2..n_in * 2 + ORDER_FIR_12, 0);
        }
        self.s_fir
            .copy_from_slice(&buf[n_in * 2..n_in * 2 + ORDER_FIR_12]);
    }
}

fn up2_hq(s: &mut [i32; 6], out: &mut [i16], input: &[i16]) {
    for (k, &sample) in input.iter().enumerate() {
        let in32 = i32::from(sample) << 10;
        let mut y = in32.wrapping_sub(s[0]);
        let mut x = smulwb(y, UP2_HQ_0[0]);
        let mut out1 = s[0].wrapping_add(x);
        s[0] = in32.wrapping_add(x);
        y = out1.wrapping_sub(s[1]);
        x = smulwb(y, UP2_HQ_0[1]);
        let mut out2 = s[1].wrapping_add(x);
        s[1] = out1.wrapping_add(x);
        y = out2.wrapping_sub(s[2]);
        x = smlawb(y, y, UP2_HQ_0[2]);
        out1 = s[2].wrapping_add(x);
        s[2] = out2.wrapping_add(x);
        out[2 * k] = sat16(rshift_round(out1, 10)) as i16;

        y = in32.wrapping_sub(s[3]);
        x = smulwb(y, UP2_HQ_1[0]);
        out1 = s[3].wrapping_add(x);
        s[3] = in32.wrapping_add(x);
        y = out1.wrapping_sub(s[4]);
        x = smulwb(y, UP2_HQ_1[1]);
        out2 = s[4].wrapping_add(x);
        s[4] = out1.wrapping_add(x);
        y = out2.wrapping_sub(s[5]);
        x = smlawb(y, y, UP2_HQ_1[2]);
        out1 = s[5].wrapping_add(x);
        s[5] = out2.wrapping_add(x);
        out[2 * k + 1] = sat16(rshift_round(out1, 10)) as i16;
    }
}
