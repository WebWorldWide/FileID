//! Band shape decoding: stereo angle, pulse vectors, folding and time-frequency changes (RFC 6716 section 4.3.4).

use super::pvq::{alg_unquant, renormalise_vector};
use super::rate::{band_width, bits2pulses, get_pulses, pulses2bits};
use super::tables::{CACHE_BITS, CACHE_INDEX, E_MEANS, EBAND_5MS, LOG_N, ORDERY_TABLE};
use super::{NB_EBANDS, SHORT_MDCT};
use crate::audio::opus::range::{BITRES, RangeDecoder};

const SPREAD_AGGRESSIVE: usize = 3;
const QTHETA_OFFSET: i32 = 4;
const QTHETA_OFFSET_TWOPHASE: i32 = 16;
const EXP2_TABLE8: [i32; 8] = [16384, 17866, 19483, 21247, 23170, 25267, 27554, 30048];

pub fn lcg_rand(seed: u32) -> u32 {
    seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223)
}

fn frac_mul16(a: i32, b: i32) -> i32 {
    (16384 + i32::from(a as i16) * i32::from(b as i16)) >> 15
}

fn bitexact_cos(x: i32) -> i32 {
    let tmp = (4096 + x * x) >> 13;
    let mut x2 = tmp;
    x2 = (32767 - x2) + frac_mul16(x2, -7651 + frac_mul16(x2, 8277 + frac_mul16(-626, x2)));
    1 + x2
}

fn ilog(x: i32) -> i32 {
    32 - (x as u32).leading_zeros() as i32
}

fn bitexact_log2tan(isin: i32, icos: i32) -> i32 {
    let lc = ilog(icos);
    let ls = ilog(isin);
    let icos = icos << (15 - lc);
    let isin = isin << (15 - ls);
    (ls - lc) * (1 << 11) + frac_mul16(isin, frac_mul16(isin, -2597) + 7932)
        - frac_mul16(icos, frac_mul16(icos, -2597) + 7932)
}

fn isqrt32(val: u32) -> u32 {
    let mut root = f64::from(val).sqrt() as u32;
    while u64::from(root) * u64::from(root) > u64::from(val) {
        root -= 1;
    }
    while u64::from(root + 1) * u64::from(root + 1) <= u64::from(val) {
        root += 1;
    }
    root
}

/// Turns normalised band shapes and log energies into MDCT coefficients; `m` is the block multiple (1 << LM).
pub fn denormalise_bands(
    x: &[f32],
    freq: &mut [f32],
    band_log_e: &[f32],
    start: usize,
    end: usize,
    m: usize,
    silence: bool,
) {
    let n = m * SHORT_MDCT;
    let mut bound = m * EBAND_5MS[end] as usize;
    let (mut start, mut end) = (start, end);
    if silence {
        bound = 0;
        start = 0;
        end = 0;
    }
    freq[..m * EBAND_5MS[start] as usize].fill(0.0);
    for i in start..end {
        let lo = m * EBAND_5MS[i] as usize;
        let hi = m * EBAND_5MS[i + 1] as usize;
        let lg = band_log_e[i] + E_MEANS[i];
        let g = lg.min(32.0).exp2();
        for j in lo..hi {
            freq[j] = x[j] * g;
        }
    }
    freq[bound..n].fill(0.0);
}

#[allow(clippy::too_many_arguments)]
pub fn anti_collapse(
    x: &mut [f32],
    collapse_masks: &[u8],
    lm: usize,
    channels: usize,
    size: usize,
    start: usize,
    end: usize,
    log_e: &[f32],
    prev1_log_e: &[f32],
    prev2_log_e: &[f32],
    pulses: &[i32],
    mut seed: u32,
) {
    for i in start..end {
        let n0 = band_width(i) as usize;
        let depth = ((1 + pulses[i]) as u32 / n0 as u32) >> lm;
        let thresh = 0.5 * (-0.125 * depth as f32).exp2();
        let sqrt_1 = 1.0 / ((n0 << lm) as f32).sqrt();
        for c in 0..channels {
            let mut prev1 = prev1_log_e[c * NB_EBANDS + i];
            let mut prev2 = prev2_log_e[c * NB_EBANDS + i];
            if channels == 1 {
                prev1 = prev1.max(prev1_log_e[NB_EBANDS + i]);
                prev2 = prev2.max(prev2_log_e[NB_EBANDS + i]);
            }
            let ediff = (log_e[c * NB_EBANDS + i] - prev1.min(prev2)).max(0.0);
            let mut r = 2.0 * (-ediff).exp2();
            if lm == 3 {
                r *= std::f32::consts::SQRT_2;
            }
            r = thresh.min(r) * sqrt_1;
            let base = c * size + ((EBAND_5MS[i] as usize) << lm);
            let band = &mut x[base..];
            let mut renormalize = false;
            for k in 0..1usize << lm {
                if collapse_masks[i * channels + c] & (1 << k) == 0 {
                    for j in 0..n0 {
                        seed = lcg_rand(seed);
                        band[(j << lm) + k] = if seed & 0x8000 != 0 { r } else { -r };
                    }
                    renormalize = true;
                }
            }
            if renormalize {
                renormalise_vector(band, n0 << lm, 1.0);
            }
        }
    }
}

fn stereo_merge(x: &mut [f32], y: &mut [f32], mid: f32, n: usize) {
    let mut xp = 0f32;
    let mut side = 0f32;
    for j in 0..n {
        xp += y[j] * x[j];
        side += y[j] * y[j];
    }
    xp *= mid;
    let el = mid * mid + side - 2.0 * xp;
    let er = mid * mid + side + 2.0 * xp;
    if er < 6e-4 || el < 6e-4 {
        y[..n].copy_from_slice(&x[..n]);
        return;
    }
    let lgain = 1.0 / el.sqrt();
    let rgain = 1.0 / er.sqrt();
    for j in 0..n {
        let l = mid * x[j];
        let r = y[j];
        x[j] = lgain * (l - r);
        y[j] = rgain * (l + r);
    }
}

fn deinterleave_hadamard(x: &mut [f32], n0: usize, stride: usize, hadamard: bool) {
    let n = n0 * stride;
    let mut tmp = [0f32; 176];
    if hadamard {
        let ordery = &ORDERY_TABLE[stride - 2..];
        for i in 0..stride {
            for j in 0..n0 {
                tmp[ordery[i] as usize * n0 + j] = x[j * stride + i];
            }
        }
    } else {
        for i in 0..stride {
            for j in 0..n0 {
                tmp[i * n0 + j] = x[j * stride + i];
            }
        }
    }
    x[..n].copy_from_slice(&tmp[..n]);
}

fn interleave_hadamard(x: &mut [f32], n0: usize, stride: usize, hadamard: bool) {
    let n = n0 * stride;
    let mut tmp = [0f32; 176];
    if hadamard {
        let ordery = &ORDERY_TABLE[stride - 2..];
        for i in 0..stride {
            for j in 0..n0 {
                tmp[j * stride + i] = x[ordery[i] as usize * n0 + j];
            }
        }
    } else {
        for i in 0..stride {
            for j in 0..n0 {
                tmp[j * stride + i] = x[i * n0 + j];
            }
        }
    }
    x[..n].copy_from_slice(&tmp[..n]);
}

fn haar1(x: &mut [f32], n0: usize, stride: usize) {
    let n0 = n0 >> 1;
    for i in 0..stride {
        for j in 0..n0 {
            let tmp1 = std::f32::consts::FRAC_1_SQRT_2 * x[stride * 2 * j + i];
            let tmp2 = std::f32::consts::FRAC_1_SQRT_2 * x[stride * (2 * j + 1) + i];
            x[stride * 2 * j + i] = tmp1 + tmp2;
            x[stride * (2 * j + 1) + i] = tmp1 - tmp2;
        }
    }
}

fn compute_qn(n: i32, b: i32, offset: i32, pulse_cap: i32, stereo: bool) -> i32 {
    let mut n2 = 2 * n - 1;
    if stereo && n == 2 {
        n2 -= 1;
    }
    let mut qb = (b + n2 * offset) / n2;
    qb = qb.min(b - pulse_cap - (4 << BITRES));
    qb = qb.min(8 << BITRES);
    if qb < (1 << BITRES >> 1) {
        1
    } else {
        let qn = EXP2_TABLE8[(qb & 7) as usize] >> (14 - (qb >> BITRES));
        (qn + 1) >> 1 << 1
    }
}

struct Ctx<'a, 'b> {
    rd: &'a mut RangeDecoder<'b>,
    band: usize,
    intensity: usize,
    spread: usize,
    tf_change: i32,
    remaining_bits: i32,
    seed: u32,
    disable_inv: bool,
}

struct Split {
    inv: bool,
    imid: i32,
    iside: i32,
    delta: i32,
    itheta: i32,
    qalloc: i32,
}

#[allow(clippy::too_many_arguments)]
fn compute_theta(
    ctx: &mut Ctx,
    n: i32,
    b: &mut i32,
    nb: i32,
    b0: i32,
    lm: i32,
    stereo: bool,
    fill: &mut u32,
) -> Split {
    let i = ctx.band;
    let pulse_cap = i32::from(LOG_N[i]) + lm * (1 << BITRES);
    let offset = (pulse_cap >> 1)
        - if stereo && n == 2 {
            QTHETA_OFFSET_TWOPHASE
        } else {
            QTHETA_OFFSET
        };
    let mut qn = compute_qn(n, *b, offset, pulse_cap, stereo);
    if stereo && i >= ctx.intensity {
        qn = 1;
    }
    let tell = ctx.rd.tell_frac() as i32;
    let mut itheta = 0i32;
    let mut inv = false;
    if qn != 1 {
        if stereo && n > 2 {
            let p0 = 3i32;
            let x0 = qn / 2;
            let ft = p0 * (x0 + 1) + x0;
            let fs = ctx.rd.decode(ft as u32) as i32;
            let x = if fs < (x0 + 1) * p0 {
                fs / p0
            } else {
                x0 + 1 + (fs - (x0 + 1) * p0)
            };
            let (fl, fh) = if x <= x0 {
                (p0 * x, p0 * (x + 1))
            } else {
                ((x - 1 - x0) + (x0 + 1) * p0, (x - x0) + (x0 + 1) * p0)
            };
            ctx.rd.update(fl as u32, fh as u32, ft as u32);
            itheta = x;
        } else if b0 > 1 || stereo {
            itheta = ctx.rd.uint(qn as u32 + 1) as i32;
        } else {
            let ft = ((qn >> 1) + 1) * ((qn >> 1) + 1);
            let fm = ctx.rd.decode(ft as u32) as i32;
            let (fs, fl);
            if fm < (((qn >> 1) * ((qn >> 1) + 1)) >> 1) {
                itheta = (isqrt32(8 * fm as u32 + 1) as i32 - 1) >> 1;
                fs = itheta + 1;
                fl = (itheta * (itheta + 1)) >> 1;
            } else {
                itheta = (2 * (qn + 1) - isqrt32(8 * (ft - fm - 1) as u32 + 1) as i32) >> 1;
                fs = qn + 1 - itheta;
                fl = ft - (((qn + 1 - itheta) * (qn + 2 - itheta)) >> 1);
            }
            ctx.rd.update(fl as u32, (fl + fs) as u32, ft as u32);
        }
        itheta = (itheta as i64 * 16384 / i64::from(qn)) as i32;
    } else if stereo {
        if *b > 2 << BITRES && ctx.remaining_bits > 2 << BITRES {
            inv = ctx.rd.bit_logp(2);
        }
        if ctx.disable_inv {
            inv = false;
        }
        itheta = 0;
    }
    let qalloc = ctx.rd.tell_frac() as i32 - tell;
    *b -= qalloc;
    let (imid, iside, delta);
    if itheta == 0 {
        imid = 32767;
        iside = 0;
        *fill &= (1u32 << nb) - 1;
        delta = -16384;
    } else if itheta == 16384 {
        imid = 0;
        iside = 32767;
        *fill &= ((1u32 << nb) - 1) << nb;
        delta = 16384;
    } else {
        imid = bitexact_cos(itheta);
        iside = bitexact_cos(16384 - itheta);
        delta = frac_mul16((n - 1) << 7, bitexact_log2tan(iside, imid));
    }
    Split {
        inv,
        imid,
        iside,
        delta,
        itheta,
        qalloc,
    }
}

fn quant_band_n1(
    ctx: &mut Ctx,
    x: &mut [f32],
    y: Option<&mut [f32]>,
    lowband_out: Option<&mut [f32]>,
) -> u32 {
    let channel = |ctx: &mut Ctx, v: &mut [f32]| {
        let mut sign = false;
        if ctx.remaining_bits >= 1 << BITRES {
            sign = ctx.rd.bits(1) == 1;
            ctx.remaining_bits -= 1 << BITRES;
        }
        v[0] = if sign { -1.0 } else { 1.0 };
    };
    channel(ctx, x);
    if let Some(y) = y {
        channel(ctx, y);
    }
    if let Some(out) = lowband_out {
        out[0] = x[0];
    }
    1
}

#[allow(clippy::too_many_arguments)]
fn quant_partition(
    ctx: &mut Ctx,
    x: &mut [f32],
    mut n: usize,
    mut b: i32,
    mut nb: i32,
    lowband: Option<&[f32]>,
    mut lm: i32,
    gain: f32,
    mut fill: u32,
) -> u32 {
    let b0 = nb;
    let i = ctx.band;
    let cache_at = CACHE_INDEX[((lm + 1) as usize) * NB_EBANDS + i] as usize;
    let cache = &CACHE_BITS[cache_at..];
    if lm != -1 && b > i32::from(cache[cache[0] as usize]) + 12 && n > 2 {
        n >>= 1;
        lm -= 1;
        if nb == 1 {
            fill = (fill & 1) | (fill << 1);
        }
        nb = (nb + 1) >> 1;
        let (xa, xb) = x.split_at_mut(n);
        let sp = compute_theta(ctx, n as i32, &mut b, nb, b0, lm, false, &mut fill);
        let mid = (1.0 / 32768.0) * sp.imid as f32;
        let side = (1.0 / 32768.0) * sp.iside as f32;
        let mut delta = sp.delta;
        if b0 > 1 && sp.itheta & 0x3fff != 0 {
            if sp.itheta > 8192 {
                delta -= delta >> (4 - lm);
            } else {
                delta = 0.min(delta + ((n as i32) << BITRES >> (5 - lm)));
            }
        }
        let mut mbits = 0.max(b.min((b - delta) / 2));
        let mut sbits = b - mbits;
        ctx.remaining_bits -= sp.qalloc;
        let next_lowband2 = lowband.map(|l| &l[n..]);
        let mut rebalance = ctx.remaining_bits;
        let mut cm;
        if mbits >= sbits {
            cm = quant_partition(ctx, xa, n, mbits, nb, lowband, lm, gain * mid, fill);
            rebalance = mbits - (rebalance - ctx.remaining_bits);
            if rebalance > 3 << BITRES && sp.itheta != 0 {
                sbits += rebalance - (3 << BITRES);
            }
            cm |= quant_partition(
                ctx,
                xb,
                n,
                sbits,
                nb,
                next_lowband2,
                lm,
                gain * side,
                fill >> nb,
            ) << (b0 >> 1);
        } else {
            cm = quant_partition(
                ctx,
                xb,
                n,
                sbits,
                nb,
                next_lowband2,
                lm,
                gain * side,
                fill >> nb,
            ) << (b0 >> 1);
            rebalance = sbits - (rebalance - ctx.remaining_bits);
            if rebalance > 3 << BITRES && sp.itheta != 16384 {
                mbits += rebalance - (3 << BITRES);
            }
            cm |= quant_partition(ctx, xa, n, mbits, nb, lowband, lm, gain * mid, fill);
        }
        cm
    } else {
        let mut q = bits2pulses(i, lm, b);
        let mut curr_bits = pulses2bits(i, lm, q);
        ctx.remaining_bits -= curr_bits;
        while ctx.remaining_bits < 0 && q > 0 {
            ctx.remaining_bits += curr_bits;
            q -= 1;
            curr_bits = pulses2bits(i, lm, q);
            ctx.remaining_bits -= curr_bits;
        }
        let mut cm = 0u32;
        if q != 0 {
            let k = get_pulses(q);
            cm = alg_unquant(x, n, k, ctx.spread, nb as usize, ctx.rd, gain);
        } else {
            let cm_mask = ((1u64 << nb) - 1) as u32;
            fill &= cm_mask;
            if fill == 0 {
                x[..n].fill(0.0);
            } else {
                match lowband {
                    None => {
                        for v in &mut x[..n] {
                            ctx.seed = lcg_rand(ctx.seed);
                            *v = ((ctx.seed as i32) >> 20) as f32;
                        }
                        cm = cm_mask;
                    }
                    Some(lb) => {
                        for (j, v) in x[..n].iter_mut().enumerate() {
                            ctx.seed = lcg_rand(ctx.seed);
                            let tmp = if ctx.seed & 0x8000 != 0 {
                                1.0 / 256.0
                            } else {
                                -1.0 / 256.0
                            };
                            *v = lb[j] + tmp;
                        }
                        cm = fill;
                    }
                }
                renormalise_vector(x, n, gain);
            }
        }
        cm
    }
}

#[allow(clippy::too_many_arguments)]
fn quant_band(
    ctx: &mut Ctx,
    x: &mut [f32],
    n: usize,
    b: i32,
    nb: i32,
    mut lowband: Option<&mut [f32]>,
    lm: i32,
    lowband_out: Option<&mut [f32]>,
    gain: f32,
    mut fill: u32,
) -> u32 {
    const BIT_INTERLEAVE: [u32; 16] = [0, 1, 1, 1, 2, 3, 3, 3, 2, 3, 3, 3, 2, 3, 3, 3];
    const BIT_DEINTERLEAVE: [u32; 16] = [
        0x00, 0x03, 0x0C, 0x0F, 0x30, 0x33, 0x3C, 0x3F, 0xC0, 0xC3, 0xCC, 0xCF, 0xF0, 0xF3, 0xFC,
        0xFF,
    ];
    let n0 = n;
    let mut b_cur = nb;
    let mut b0 = nb;
    let long_blocks = b0 == 1;
    let mut n_b = n / nb as usize;
    if n == 1 {
        return quant_band_n1(ctx, x, None, lowband_out);
    }
    let mut tf_change = ctx.tf_change;
    let mut time_divide = 0;
    let mut recombine = 0;
    if tf_change > 0 {
        recombine = tf_change;
    }
    for k in 0..recombine {
        if let Some(lb) = lowband.as_deref_mut() {
            haar1(lb, n >> k, 1 << k);
        }
        fill = BIT_INTERLEAVE[(fill & 0xF) as usize] | BIT_INTERLEAVE[(fill >> 4) as usize] << 2;
    }
    b_cur >>= recombine;
    n_b <<= recombine;
    while n_b & 1 == 0 && tf_change < 0 {
        if let Some(lb) = lowband.as_deref_mut() {
            haar1(lb, n_b, b_cur as usize);
        }
        fill |= fill << b_cur;
        b_cur <<= 1;
        n_b >>= 1;
        time_divide += 1;
        tf_change += 1;
    }
    b0 = b_cur;
    let n_b0 = n_b;
    if b0 > 1
        && let Some(lb) = lowband.as_deref_mut()
    {
        deinterleave_hadamard(
            lb,
            n_b >> recombine,
            (b0 << recombine) as usize,
            long_blocks,
        );
    }
    let mut cm = quant_partition(ctx, x, n, b, b_cur, lowband.as_deref(), lm, gain, fill);

    if b0 > 1 {
        interleave_hadamard(x, n_b >> recombine, (b0 << recombine) as usize, long_blocks);
    }
    n_b = n_b0;
    b_cur = b0;
    for _ in 0..time_divide {
        b_cur >>= 1;
        n_b <<= 1;
        cm |= cm >> b_cur;
        haar1(x, n_b, b_cur as usize);
    }
    for k in 0..recombine {
        cm = BIT_DEINTERLEAVE[cm as usize];
        haar1(x, n0 >> k, 1 << k);
    }
    b_cur <<= recombine;
    if let Some(out) = lowband_out {
        let scale = (n0 as f32).sqrt();
        for j in 0..n0 {
            out[j] = scale * x[j];
        }
    }
    cm & ((1u32 << b_cur) - 1)
}

#[allow(clippy::too_many_arguments)]
fn quant_band_stereo(
    ctx: &mut Ctx,
    x: &mut [f32],
    y: &mut [f32],
    n: usize,
    mut b: i32,
    nb: i32,
    lowband: Option<&mut [f32]>,
    lm: i32,
    lowband_out: Option<&mut [f32]>,
    mut fill: u32,
) -> u32 {
    if n == 1 {
        return quant_band_n1(ctx, x, Some(y), lowband_out);
    }
    let orig_fill = fill;
    let sp = compute_theta(ctx, n as i32, &mut b, nb, nb, lm, true, &mut fill);
    let mid = (1.0 / 32768.0) * sp.imid as f32;
    let side = (1.0 / 32768.0) * sp.iside as f32;
    let mut cm;
    if n == 2 {
        let mut mbits = b;
        let mut sbits = 0;
        if sp.itheta != 0 && sp.itheta != 16384 {
            sbits = 1 << BITRES;
        }
        mbits -= sbits;
        let c = sp.itheta > 8192;
        ctx.remaining_bits -= sp.qalloc + sbits;
        let mut sign = 0i32;
        if sbits != 0 {
            sign = ctx.rd.bits(1) as i32;
        }
        let sign = 1 - 2 * sign;
        let (x2, y2) = if c {
            (&mut *y, &mut *x)
        } else {
            (&mut *x, &mut *y)
        };
        cm = quant_band(
            ctx,
            x2,
            n,
            mbits,
            nb,
            lowband,
            lm,
            lowband_out,
            1.0,
            orig_fill,
        );
        y2[0] = -(sign as f32) * x2[1];
        y2[1] = sign as f32 * x2[0];
        x[0] *= mid;
        x[1] *= mid;
        y[0] *= side;
        y[1] *= side;
        let tmp = x[0];
        x[0] = tmp - y[0];
        y[0] += tmp;
        let tmp = x[1];
        x[1] = tmp - y[1];
        y[1] += tmp;
    } else {
        let mut mbits = 0.max(b.min((b - sp.delta) / 2));
        let mut sbits = b - mbits;
        ctx.remaining_bits -= sp.qalloc;
        let mut rebalance = ctx.remaining_bits;
        if mbits >= sbits {
            cm = quant_band(ctx, x, n, mbits, nb, lowband, lm, lowband_out, 1.0, fill);
            rebalance = mbits - (rebalance - ctx.remaining_bits);
            if rebalance > 3 << BITRES && sp.itheta != 0 {
                sbits += rebalance - (3 << BITRES);
            }
            cm |= quant_band(ctx, y, n, sbits, nb, None, lm, None, side, fill >> nb);
        } else {
            cm = quant_band(ctx, y, n, sbits, nb, None, lm, None, side, fill >> nb);
            rebalance = sbits - (rebalance - ctx.remaining_bits);
            if rebalance > 3 << BITRES && sp.itheta != 16384 {
                mbits += rebalance - (3 << BITRES);
            }
            cm |= quant_band(ctx, x, n, mbits, nb, lowband, lm, lowband_out, 1.0, fill);
        }
        stereo_merge(x, y, mid, n);
    }
    if sp.inv {
        for v in &mut y[..n] {
            *v = -*v;
        }
    }
    cm
}

pub struct BandParams<'a> {
    pub start: usize,
    pub end: usize,
    pub pulses: &'a [i32; NB_EBANDS],
    pub short_blocks: bool,
    pub spread: usize,
    pub dual_stereo: bool,
    pub intensity: usize,
    pub tf_res: &'a [i32; NB_EBANDS],
    pub total_bits: i32,
    pub balance: i32,
    pub lm: usize,
    pub coded_bands: usize,
    pub disable_inv: bool,
}

/// Decodes every band's shape into `x` (one channel after the other, `m * 120` values each) and returns the
/// collapse masks, one byte per band and channel.
pub fn quant_all_bands(
    p: &BandParams,
    x: &mut [f32],
    channels: usize,
    rd: &mut RangeDecoder,
    seed: &mut u32,
) -> [u8; 2 * NB_EBANDS] {
    let m = 1usize << p.lm;
    let nb = if p.short_blocks { m as i32 } else { 1 };
    let norm_offset = m * EBAND_5MS[p.start] as usize;
    let norm_len = m * EBAND_5MS[NB_EBANDS - 1] as usize - norm_offset;
    let mut norm = vec![0f32; 2 * norm_len + 2 * m * 24];
    let (mut norm_a, mut norm_b) = norm.split_at_mut(norm_len + m * 24);
    let channel_len = m * SHORT_MDCT;
    let mut collapse_masks = [0u8; 2 * NB_EBANDS];
    let mut ctx = Ctx {
        rd,
        band: 0,
        intensity: p.intensity,
        spread: p.spread,
        tf_change: 0,
        remaining_bits: 0,
        seed: *seed,
        disable_inv: p.disable_inv,
    };
    let mut lowband_offset = 0usize;
    let mut update_lowband = true;
    let mut dual_stereo = p.dual_stereo;
    let mut balance = p.balance;
    let (x_all, y_all) = x.split_at_mut(channel_len);
    let mut y_opt = if channels == 2 {
        Some(&mut y_all[..channel_len])
    } else {
        None
    };

    for i in p.start..p.end {
        ctx.band = i;
        let last = i == p.end - 1;
        let lo = m * EBAND_5MS[i] as usize;
        let n = m * EBAND_5MS[i + 1] as usize - lo;
        let tell = ctx.rd.tell_frac() as i32;
        if i != p.start {
            balance -= tell;
        }
        let remaining_bits = p.total_bits - tell - 1;
        ctx.remaining_bits = remaining_bits;
        let b = if i < p.coded_bands {
            let curr_balance = balance / (3.min(p.coded_bands - i)) as i32;
            0.max(16383.min((remaining_bits + 1).min(p.pulses[i] + curr_balance)))
        } else {
            0
        };
        if (lo as i64 - n as i64 >= (m * EBAND_5MS[p.start] as usize) as i64 || i == p.start + 1)
            && (update_lowband || lowband_offset == 0)
        {
            lowband_offset = i;
        }
        if i == p.start + 1 {
            special_hybrid_folding(norm_a, norm_b, p.start, m, dual_stereo);
        }
        let tf_change = p.tf_res[i];
        ctx.tf_change = tf_change;

        let mut effective_lowband: Option<usize> = None;
        let (mut x_cm, mut y_cm);
        if lowband_offset != 0 && (p.spread != SPREAD_AGGRESSIVE || nb > 1 || tf_change < 0) {
            let eff = (m * EBAND_5MS[lowband_offset] as usize)
                .saturating_sub(norm_offset)
                .saturating_sub(n);
            effective_lowband = Some(eff);
            let mut fold_start = lowband_offset;
            loop {
                fold_start -= 1;
                if m * EBAND_5MS[fold_start] as usize <= eff + norm_offset {
                    break;
                }
            }
            let mut fold_end = lowband_offset - 1;
            loop {
                fold_end += 1;
                if !(fold_end < i && m * (EBAND_5MS[fold_end] as usize) < eff + norm_offset + n) {
                    break;
                }
            }
            x_cm = 0u32;
            y_cm = 0u32;
            for fold_i in fold_start..fold_end {
                x_cm |= u32::from(collapse_masks[fold_i * channels]);
                y_cm |= u32::from(collapse_masks[fold_i * channels + channels - 1]);
            }
        } else {
            x_cm = (1u32 << nb) - 1;
            y_cm = x_cm;
        }
        if dual_stereo && i == p.intensity {
            dual_stereo = false;
            for j in 0..lo - norm_offset {
                norm_a[j] = 0.5 * (norm_a[j] + norm_b[j]);
            }
        }
        let out_at = lo - norm_offset;
        let x_band = &mut x_all[lo..lo + n];
        if dual_stereo {
            let y_band =
                &mut y_opt.as_deref_mut().expect("dual stereo has two channels")[lo..lo + n];
            let mut low_x = effective_lowband.map(|e| norm_a[e..e + n].to_vec());
            let (head, _) = norm_a.split_at_mut(out_at + n);
            let out_x = if last {
                None
            } else {
                Some(&mut head[out_at..])
            };
            x_cm = quant_band(
                &mut ctx,
                x_band,
                n,
                b / 2,
                nb,
                low_x.as_deref_mut(),
                p.lm as i32,
                out_x,
                1.0,
                x_cm,
            );
            let mut low_y = effective_lowband.map(|e| norm_b[e..e + n].to_vec());
            let (head, _) = norm_b.split_at_mut(out_at + n);
            let out_y = if last {
                None
            } else {
                Some(&mut head[out_at..])
            };
            y_cm = quant_band(
                &mut ctx,
                y_band,
                n,
                b / 2,
                nb,
                low_y.as_deref_mut(),
                p.lm as i32,
                out_y,
                1.0,
                y_cm,
            );
        } else {
            let mut low = effective_lowband.map(|e| norm_a[e..e + n].to_vec());
            let (head, _) = norm_a.split_at_mut(out_at + n);
            let out = if last {
                None
            } else {
                Some(&mut head[out_at..])
            };
            if let Some(y_all) = y_opt.as_deref_mut() {
                let y_band = &mut y_all[lo..lo + n];
                x_cm = quant_band_stereo(
                    &mut ctx,
                    x_band,
                    y_band,
                    n,
                    b,
                    nb,
                    low.as_deref_mut(),
                    p.lm as i32,
                    out,
                    x_cm | y_cm,
                );
            } else {
                x_cm = quant_band(
                    &mut ctx,
                    x_band,
                    n,
                    b,
                    nb,
                    low.as_deref_mut(),
                    p.lm as i32,
                    out,
                    1.0,
                    x_cm | y_cm,
                );
            }
            y_cm = x_cm;
        }
        collapse_masks[i * channels] = x_cm as u8;
        collapse_masks[i * channels + channels - 1] = y_cm as u8;
        balance += p.pulses[i] + tell;
        update_lowband = b > (n as i32) << BITRES;
    }
    *seed = ctx.seed;
    let _ = (&mut norm_a, &mut norm_b);
    collapse_masks
}

fn special_hybrid_folding(
    norm: &mut [f32],
    norm2: &mut [f32],
    start: usize,
    m: usize,
    dual_stereo: bool,
) {
    let n1 = m * band_width(start) as usize;
    let n2 = m * band_width(start + 1) as usize;
    norm.copy_within(2 * n1 - n2..n1, n1);
    if dual_stereo {
        norm2.copy_within(2 * n1 - n2..n1, n1);
    }
}
