//! Chroma upsampling with jpeg-decoder's filters: triangle (3:1) for 2:1 ratios, replication otherwise.

/// Horizontal 2:1. `out` holds `2 * input.len()` samples.
pub fn h2v1(input: &[u8], out: &mut [u8]) {
    let w = input.len();
    if w == 1 {
        out[0] = input[0];
        out[1] = input[0];
        return;
    }
    out[0] = input[0];
    out[1] = ((u32::from(input[0]) * 3 + u32::from(input[1]) + 2) >> 2) as u8;
    for i in 1..w - 1 {
        let s = 3 * u32::from(input[i]) + 2;
        out[i * 2] = ((s + u32::from(input[i - 1])) >> 2) as u8;
        out[i * 2 + 1] = ((s + u32::from(input[i + 1])) >> 2) as u8;
    }
    out[(w - 1) * 2] = ((u32::from(input[w - 1]) * 3 + u32::from(input[w - 2]) + 2) >> 2) as u8;
    out[(w - 1) * 2 + 1] = input[w - 1];
}

/// Vertical 2:1 between the near and far rows.
pub fn v2(near: &[u8], far: &[u8], out: &mut [u8]) {
    for ((o, &n), &f) in out.iter_mut().zip(near).zip(far) {
        *o = ((3 * u16::from(n) + u16::from(f) + 2) >> 2) as u8;
    }
}

/// Both directions 2:1. `scratch` is a row of 16-bit sums with `near.len()` entries.
pub fn h2v2(near: &[u8], far: &[u8], scratch: &mut [u16], out: &mut [u8]) {
    let w = near.len();
    let t = &mut scratch[..w];
    for ((t, &n), &f) in t.iter_mut().zip(near).zip(far) {
        *t = 3 * u16::from(n) + u16::from(f);
    }
    if w == 1 {
        let v = ((t[0] + 2) >> 2) as u8;
        out[0] = v;
        out[1] = v;
        return;
    }
    out[0] = ((t[0] + 2) >> 2) as u8;
    for i in 1..w {
        let (t0, t1) = (t[i - 1], t[i]);
        out[i * 2 - 1] = ((3 * t0 + t1 + 8) >> 4) as u8;
        out[i * 2] = ((3 * t1 + t0 + 8) >> 4) as u8;
    }
    out[w * 2 - 1] = ((t[w - 1] + 2) >> 2) as u8;
}

/// Replication by integer factors.
pub fn replicate(input: &[u8], hf: usize, out: &mut [u8]) {
    for (chunk, &v) in out.chunks_exact_mut(hf).zip(input) {
        chunk.fill(v);
    }
}
