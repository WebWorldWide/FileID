//! The inverse MDCT used by CELT, built on a mixed-radix complex FFT.

use super::tables::WINDOW_120;

pub const OVERLAP: usize = 120;
pub const SHORT_MDCT: usize = 120;
pub const MAX_LM: usize = 3;
const MAX_SHIFT: usize = 3;
const MAX_N: usize = (2 * SHORT_MDCT) << MAX_LM;

#[derive(Clone, Copy, Default)]
struct Cpx {
    re: f32,
    im: f32,
}

struct Fft {
    n: usize,
    factors: Vec<usize>,
    twiddles: Vec<Cpx>,
}

impl Fft {
    fn new(n: usize) -> Self {
        let mut factors = Vec::new();
        let mut rest = n;
        for p in [4, 2, 3, 5] {
            while rest.is_multiple_of(p) {
                factors.push(p);
                rest /= p;
            }
        }
        debug_assert_eq!(rest, 1);
        let twiddles = (0..n)
            .map(|k| {
                let phase = -2.0 * std::f64::consts::PI * k as f64 / n as f64;
                Cpx {
                    re: phase.cos() as f32,
                    im: phase.sin() as f32,
                }
            })
            .collect();
        Self {
            n,
            factors,
            twiddles,
        }
    }

    fn transform(&self, input: &[Cpx], out: &mut [Cpx]) {
        self.work(out, input, 1, self.n, &self.factors);
    }

    fn work(&self, out: &mut [Cpx], input: &[Cpx], in_stride: usize, n: usize, factors: &[usize]) {
        let p = factors[0];
        let m = n / p;
        if m == 1 {
            for j in 0..p {
                out[j] = input[j * in_stride];
            }
        } else {
            for j in 0..p {
                self.work(
                    &mut out[j * m..(j + 1) * m],
                    &input[j * in_stride..],
                    in_stride * p,
                    m,
                    &factors[1..],
                );
            }
        }
        let tw_stride = self.n / n;
        let root = self.n / p;
        let mut tmp = [Cpx::default(); 5];
        for u in 0..m {
            for q in 0..p {
                let v = out[u + q * m];
                let w = self.twiddles[u * q * tw_stride];
                tmp[q] = Cpx {
                    re: v.re * w.re - v.im * w.im,
                    im: v.re * w.im + v.im * w.re,
                };
            }
            for q2 in 0..p {
                let mut acc = tmp[0];
                for (q1, t) in tmp.iter().enumerate().take(p).skip(1) {
                    let w = self.twiddles[(q1 * q2 % p) * root];
                    acc.re += t.re * w.re - t.im * w.im;
                    acc.im += t.re * w.im + t.im * w.re;
                }
                out[u + q2 * m] = acc;
            }
        }
    }
}

pub struct Imdct {
    ffts: Vec<Fft>,
    trig: Vec<Vec<f32>>,
}

impl Imdct {
    pub fn new() -> Self {
        let n = (2 * SHORT_MDCT) << MAX_LM;
        let ffts = (0..=MAX_SHIFT)
            .map(|shift| Fft::new(n >> 2 >> shift))
            .collect();
        let trig = (0..=MAX_SHIFT)
            .map(|shift| {
                let size = n >> shift;
                (0..size / 2)
                    .map(|i| {
                        (2.0 * std::f64::consts::PI * (i as f64 + 0.125) / size as f64).cos() as f32
                    })
                    .collect()
            })
            .collect();
        Self { ffts, trig }
    }

    /// Transforms the coefficients read from `input` with `stride`, then windows and folds the result for
    /// overlap-add with the samples already in `out`, which it writes from `out[0]`.
    pub fn backward(&self, input: &[f32], stride: usize, out: &mut [f32], shift: usize) {
        let n = MAX_N >> shift;
        let n2 = n >> 1;
        let n4 = n >> 2;
        let trig = &self.trig[shift];
        let fft = &self.ffts[shift];
        let half_overlap = OVERLAP >> 1;

        let mut z = [Cpx::default(); MAX_N / 4];
        for i in 0..n4 {
            let x1 = input[2 * i * stride];
            let x2 = input[(n2 - 1 - 2 * i) * stride];
            let yr = x2 * trig[i] + x1 * trig[n4 + i];
            let yi = x1 * trig[i] - x2 * trig[n4 + i];
            z[i] = Cpx { re: yi, im: yr };
        }
        let mut y = [Cpx::default(); MAX_N / 4];
        fft.transform(&z[..n4], &mut y[..n4]);

        let buf = &mut out[half_overlap..half_overlap + n2];
        for i in 0..n4 {
            buf[2 * i] = y[i].re;
            buf[2 * i + 1] = y[i].im;
        }
        let (mut p0, mut p1) = (0usize, n2 - 2);
        for i in 0..(n4 + 1) >> 1 {
            let (re, im) = (buf[p0 + 1], buf[p0]);
            let (t0, t1) = (trig[i], trig[n4 + i]);
            let yr = re * t0 + im * t1;
            let yi = re * t1 - im * t0;
            let (re, im) = (buf[p1 + 1], buf[p1]);
            buf[p0] = yr;
            buf[p1 + 1] = yi;
            let (t0, t1) = (trig[n4 - i - 1], trig[n2 - i - 1]);
            let yr = re * t0 + im * t1;
            let yi = re * t1 - im * t0;
            buf[p1] = yr;
            buf[p0 + 1] = yi;
            p0 += 2;
            p1 = p1.wrapping_sub(2);
        }

        let (mut lo, mut hi) = (0usize, OVERLAP - 1);
        for i in 0..OVERLAP / 2 {
            let (w1, w2) = (WINDOW_120[i], WINDOW_120[OVERLAP - 1 - i]);
            let x1 = out[hi];
            let x2 = out[lo];
            out[lo] = w2 * x2 - w1 * x1;
            out[hi] = w1 * x2 + w2 * x1;
            lo += 1;
            hi -= 1;
        }
    }
}
