//! Pyramid vector quantiser decoding: pulse-vector index to integer vector, then to a unit-norm shape.

use crate::audio::opus::range::RangeDecoder;

pub const SPREAD_NONE: usize = 0;

fn unext(ui: &mut [u32], len: usize, mut ui0: u32) {
    let mut j = 1;
    loop {
        let ui1 = ui[j].wrapping_add(ui[j - 1]).wrapping_add(ui0);
        ui[j - 1] = ui0;
        ui0 = ui1;
        j += 1;
        if j >= len {
            break;
        }
    }
    ui[j - 1] = ui0;
}

fn uprev(ui: &mut [u32], n: usize, mut ui0: u32) {
    let mut j = 1;
    loop {
        let ui1 = ui[j].wrapping_sub(ui[j - 1]).wrapping_sub(ui0);
        ui[j - 1] = ui0;
        ui0 = ui1;
        j += 1;
        if j >= n {
            break;
        }
    }
    ui[j - 1] = ui0;
}

fn ncwrs_urow(n: usize, k: usize, u: &mut [u32]) -> u32 {
    let len = k + 2;
    u[0] = 0;
    u[1] = 1;
    for (kk, slot) in u.iter_mut().enumerate().take(len).skip(2) {
        *slot = ((kk << 1) - 1) as u32;
    }
    for _ in 2..n {
        unext(&mut u[1..], k + 1, 1);
    }
    u[k].wrapping_add(u[k + 1])
}

fn cwrsi(n: usize, mut k: usize, mut index: u32, y: &mut [i32], u: &mut [u32]) -> f32 {
    let mut yy = 0f32;
    for slot in y.iter_mut().take(n) {
        let p = u[k + 1];
        let s = if index >= p { -1i32 } else { 0 };
        index = index.wrapping_sub(p & s as u32);
        let yj = k;
        let mut p = u[k];
        while p > index {
            k -= 1;
            p = u[k];
        }
        index = index.wrapping_sub(p);
        let val = ((yj - k) as i32 + s) ^ s;
        *slot = val;
        yy += (val as f32) * (val as f32);
        uprev(u, k + 2, 0);
    }
    yy
}

/// Reads the pulse vector for `n` dimensions and `k` pulses into `y` and returns its energy.
pub fn decode_pulses(y: &mut [i32], n: usize, k: usize, rd: &mut RangeDecoder) -> f32 {
    let mut u = [0u32; 130];
    let total = ncwrs_urow(n, k, &mut u);
    let index = rd.uint(total);
    cwrsi(n, k, index, y, &mut u)
}

fn exp_rotation1(x: &mut [f32], len: usize, stride: usize, c: f32, s: f32) {
    let ms = -s;
    for i in 0..len.saturating_sub(stride) {
        let (x1, x2) = (x[i], x[i + stride]);
        x[i + stride] = c * x2 + s * x1;
        x[i] = c * x1 + ms * x2;
    }
    if len > 2 * stride {
        for i in (0..=len - 2 * stride - 1).rev() {
            let (x1, x2) = (x[i], x[i + stride]);
            x[i + stride] = c * x2 + s * x1;
            x[i] = c * x1 + ms * x2;
        }
    }
}

pub fn exp_rotation(x: &mut [f32], len: usize, dir: i32, stride: usize, k: usize, spread: usize) {
    const SPREAD_FACTOR: [usize; 3] = [15, 10, 5];
    if 2 * k >= len || spread == SPREAD_NONE {
        return;
    }
    let factor = SPREAD_FACTOR[spread - 1];
    let gain = len as f32 / (len + factor * k) as f32;
    let theta = 0.5 * gain * gain;
    let c = (0.5 * std::f32::consts::PI * theta).cos();
    let s = (0.5 * std::f32::consts::PI * (1.0 - theta)).cos();
    let mut stride2 = 0;
    if len >= 8 * stride {
        stride2 = 1;
        while (stride2 * stride2 + stride2) * stride + (stride >> 2) < len {
            stride2 += 1;
        }
    }
    let len = len / stride;
    for i in 0..stride {
        let block = &mut x[i * len..(i + 1) * len];
        if dir < 0 {
            if stride2 != 0 {
                exp_rotation1(block, len, stride2, s, c);
            }
            exp_rotation1(block, len, 1, c, s);
        } else {
            exp_rotation1(block, len, 1, c, -s);
            if stride2 != 0 {
                exp_rotation1(block, len, stride2, s, -c);
            }
        }
    }
}

fn extract_collapse_mask(iy: &[i32], n: usize, b: usize) -> u32 {
    if b <= 1 {
        return 1;
    }
    let n0 = n / b;
    let mut mask = 0u32;
    for i in 0..b {
        let tmp = iy[i * n0..(i + 1) * n0]
            .iter()
            .fold(0u32, |acc, &v| acc | v as u32);
        mask |= u32::from(tmp != 0) << i;
    }
    mask
}

/// Decodes one band's shape into `x` with the given gain; returns the collapse mask.
pub fn alg_unquant(
    x: &mut [f32],
    n: usize,
    k: usize,
    spread: usize,
    b: usize,
    rd: &mut RangeDecoder,
    gain: f32,
) -> u32 {
    let mut iy = [0i32; 256];
    let ryy = decode_pulses(&mut iy, n, k, rd);
    let g = (1.0 / ryy.sqrt()) * gain;
    for i in 0..n {
        x[i] = g * iy[i] as f32;
    }
    exp_rotation(x, n, -1, b, k, spread);
    extract_collapse_mask(&iy, n, b)
}

pub fn renormalise_vector(x: &mut [f32], n: usize, gain: f32) {
    let e = 1e-15 + x[..n].iter().map(|v| v * v).sum::<f32>();
    let g = (1.0 / e.sqrt()) * gain;
    for v in &mut x[..n] {
        *v *= g;
    }
}
