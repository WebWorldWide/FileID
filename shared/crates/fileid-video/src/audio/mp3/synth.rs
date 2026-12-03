//! Constants shared by the decoders and the 32-band polyphase synthesis filter bank.

use std::f64::consts::PI;
use std::sync::OnceLock;

use super::tables::SYNTHESIS_WINDOW_Q16;

pub struct Constants {
    matrix: [[f32; 32]; 64],
    window: [f32; 512],
    pub pow43: Vec<f32>,
    pub imdct36: [[f32; 18]; 36],
    pub imdct12: [[f32; 6]; 12],
    pub window36: [[f32; 36]; 4],
    pub window12: [f32; 12],
    pub alias_cs: [f32; 8],
    pub alias_ca: [f32; 8],
}

pub fn constants() -> &'static Constants {
    static CONSTANTS: OnceLock<Constants> = OnceLock::new();
    CONSTANTS.get_or_init(|| {
        let mut matrix = [[0f32; 32]; 64];
        for (i, row) in matrix.iter_mut().enumerate() {
            for (k, cell) in row.iter_mut().enumerate() {
                *cell = (((16 + i) * (2 * k + 1)) as f64 * PI / 64.0).cos() as f32;
            }
        }
        let window = SYNTHESIS_WINDOW_Q16.map(|v| v as f32 / 65536.0);
        let pow43 = (0..8207)
            .map(|i| (i as f64).powf(4.0 / 3.0) as f32)
            .collect();
        let mut imdct36 = [[0f32; 18]; 36];
        for (i, row) in imdct36.iter_mut().enumerate() {
            for (k, cell) in row.iter_mut().enumerate() {
                *cell = (PI / 72.0 * (2 * i + 1 + 18) as f64 * (2 * k + 1) as f64).cos() as f32;
            }
        }
        let mut imdct12 = [[0f32; 6]; 12];
        for (i, row) in imdct12.iter_mut().enumerate() {
            for (k, cell) in row.iter_mut().enumerate() {
                *cell = (PI / 24.0 * (2 * i + 1 + 6) as f64 * (2 * k + 1) as f64).cos() as f32;
            }
        }
        let long = |i: usize| (PI / 36.0 * (i as f64 + 0.5)).sin() as f32;
        let short = |i: usize| (PI / 12.0 * (i as f64 + 0.5)).sin() as f32;
        let mut window36 = [[0f32; 36]; 4];
        for i in 0..36 {
            window36[0][i] = long(i);
            window36[1][i] = match i {
                0..=17 => long(i),
                18..=23 => 1.0,
                24..=29 => short(i - 18),
                _ => 0.0,
            };
            window36[3][i] = match i {
                0..=5 => 0.0,
                6..=11 => short(i - 6),
                12..=17 => 1.0,
                _ => long(i),
            };
        }
        let mut window12 = [0f32; 12];
        for (i, w) in window12.iter_mut().enumerate() {
            *w = short(i);
        }
        let c = [
            -0.6, -0.535, -0.33, -0.185, -0.095, -0.041, -0.0142, -0.0037f64,
        ];
        let alias_cs = c.map(|c| (1.0 / (1.0 + c * c).sqrt()) as f32);
        let alias_ca = c.map(|c| (c / (1.0 + c * c).sqrt()) as f32);
        Constants {
            matrix,
            window,
            pow43,
            imdct36,
            imdct12,
            window36,
            window12,
            alias_cs,
            alias_ca,
        }
    })
}

pub struct Synth {
    v: [f32; 1024],
    offset: usize,
}

impl Default for Synth {
    fn default() -> Self {
        Self {
            v: [0.0; 1024],
            offset: 0,
        }
    }
}

impl Synth {
    /// Turns one time slot of 32 subband samples into 32 PCM samples.
    pub fn push(&mut self, subbands: &[f32; 32], out: &mut [f32]) {
        let c = constants();
        self.offset = (self.offset + 1024 - 64) & 1023;
        for (i, row) in c.matrix.iter().enumerate() {
            let sum: f32 = row.iter().zip(subbands).map(|(a, b)| a * b).sum();
            self.v[(self.offset + i) & 1023] = sum;
        }
        let at = |n: usize| self.v[(self.offset + n) & 1023];
        for (j, sample) in out.iter_mut().enumerate().take(32) {
            let mut acc = 0f32;
            for p in 0..8 {
                acc += c.window[j + 64 * p] * at(128 * p + j)
                    + c.window[j + 64 * p + 32] * at(128 * p + 96 + j);
            }
            *sample = acc;
        }
    }
}
