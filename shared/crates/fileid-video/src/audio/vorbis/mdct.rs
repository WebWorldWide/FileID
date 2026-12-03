//! Inverse MDCT through a DCT-IV computed with a complex FFT of a quarter of the block size.

pub(super) struct Mdct {
    size: usize,
    pre: Vec<(f32, f32)>,
    post: Vec<(f32, f32)>,
    twiddle: Vec<(f32, f32)>,
    reverse: Vec<usize>,
    spectrum: Vec<f32>,
    work: Vec<(f32, f32)>,
}

impl Mdct {
    /// `size` is the block size, a power of two of at least 8.
    pub fn new(size: usize) -> Self {
        let m = size / 2;
        let k = m / 2;
        let angle = |x: f64| -std::f64::consts::PI * x / m as f64;
        let rotation = |a: f64| (a.cos() as f32, a.sin() as f32);
        let bits = k.trailing_zeros();
        Self {
            size,
            pre: (0..k).map(|j| rotation(angle(j as f64 + 0.125))).collect(),
            post: (0..k).map(|j| rotation(angle(j as f64 + 0.125))).collect(),
            twiddle: (0..k / 2)
                .map(|j| rotation(-2.0 * std::f64::consts::PI * j as f64 / k as f64))
                .collect(),
            reverse: (0..k)
                .map(|i| {
                    if bits == 0 {
                        0
                    } else {
                        i.reverse_bits() >> (usize::BITS - bits)
                    }
                })
                .collect(),
            spectrum: vec![0.0; m],
            work: vec![(0.0, 0.0); k],
        }
    }

    fn fft(&mut self) {
        let k = self.work.len();
        let mut span = 1;
        while span < k {
            let stride = k / (span * 2);
            for start in (0..k).step_by(span * 2) {
                for i in 0..span {
                    let (wr, wi) = self.twiddle[i * stride];
                    let (ar, ai) = self.work[start + i];
                    let (br, bi) = self.work[start + i + span];
                    let (tr, ti) = (br * wr - bi * wi, br * wi + bi * wr);
                    self.work[start + i] = (ar + tr, ai + ti);
                    self.work[start + i + span] = (ar - tr, ai - ti);
                }
            }
            span *= 2;
        }
    }

    /// Transforms `size / 2` coefficients into `size` unwindowed samples.
    pub fn inverse(&mut self, coefficients: &[f32], out: &mut [f32]) {
        let m = self.size / 2;
        let k = m / 2;
        for j in 0..k {
            let (re, im) = (coefficients[2 * j], coefficients[m - 1 - 2 * j]);
            let (c, s) = self.pre[j];
            self.work[self.reverse[j]] = (re * c - im * s, re * s + im * c);
        }
        self.fft();
        for j in 0..k {
            let (re, im) = self.work[j];
            let (c, s) = self.post[j];
            self.spectrum[2 * j] = re * c - im * s;
            self.spectrum[m - 1 - 2 * j] = -(re * s + im * c);
        }
        let u = &self.spectrum;
        let quarter = m / 2;
        for (n, slot) in out.iter_mut().enumerate().take(self.size) {
            *slot = if n < quarter {
                u[n + quarter]
            } else if n < 3 * quarter {
                -u[3 * quarter - 1 - n]
            } else {
                -u[n - 3 * quarter]
            };
        }
    }
}

#[cfg(test)]
mod tests {
    use super::Mdct;

    fn direct(coefficients: &[f32]) -> Vec<f64> {
        let n = coefficients.len() * 2;
        (0..n)
            .map(|i| {
                coefficients
                    .iter()
                    .enumerate()
                    .map(|(k, &c)| {
                        let phase = 2.0 * std::f64::consts::PI / n as f64
                            * (i as f64 + 0.5 + n as f64 / 4.0)
                            * (k as f64 + 0.5);
                        f64::from(c) * phase.cos()
                    })
                    .sum()
            })
            .collect()
    }

    #[test]
    fn matches_the_defining_sum_at_every_block_size() {
        for bits in 6..=13 {
            let n = 1usize << bits;
            let coefficients: Vec<f32> = (0..n / 2)
                .map(|i| ((i * 7919 % 101) as f32 - 50.0) / 50.0)
                .collect();
            let mut out = vec![0f32; n];
            Mdct::new(n).inverse(&coefficients, &mut out);
            let expected = direct(&coefficients);
            let worst = out
                .iter()
                .zip(&expected)
                .map(|(a, b)| (f64::from(*a) - b).abs())
                .fold(0.0, f64::max);
            assert!(worst < 2e-3, "size {n}: worst error {worst}");
        }
    }
}
