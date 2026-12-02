//! Bit allocation across bands (RFC 6716 section 4.3.3) and the pulse-count cache.

use super::NB_EBANDS;
use super::tables::{
    BAND_ALLOCATION, CACHE_BITS, CACHE_CAPS, CACHE_INDEX, EBAND_5MS, LOG_N, LOG2_FRAC_TABLE,
};
use crate::audio::opus::range::{BITRES, RangeDecoder};

pub const MAX_FINE_BITS: i32 = 8;
const FINE_OFFSET: i32 = 21;
const LOG_MAX_PSEUDO: usize = 6;
const ALLOC_STEPS: i32 = 6;
const NB_ALLOC_VECTORS: usize = 11;

pub fn band_width(i: usize) -> i32 {
    i32::from(EBAND_5MS[i + 1] - EBAND_5MS[i])
}

pub fn get_pulses(i: usize) -> usize {
    if i < 8 {
        i
    } else {
        (8 + (i & 7)) << ((i >> 3) - 1)
    }
}

fn cache_for(band: usize, lm_plus_one: usize) -> &'static [u8] {
    let at = CACHE_INDEX[lm_plus_one * NB_EBANDS + band];
    &CACHE_BITS[at as usize..]
}

pub fn bits2pulses(band: usize, lm: i32, bits: i32) -> usize {
    let cache = cache_for(band, (lm + 1) as usize);
    let mut lo = 0usize;
    let mut hi = cache[0] as usize;
    let bits = bits - 1;
    for _ in 0..LOG_MAX_PSEUDO {
        let mid = (lo + hi + 1) >> 1;
        if i32::from(cache[mid]) >= bits {
            hi = mid;
        } else {
            lo = mid;
        }
    }
    let below = if lo == 0 { -1 } else { i32::from(cache[lo]) };
    if bits - below <= i32::from(cache[hi]) - bits {
        lo
    } else {
        hi
    }
}

pub fn pulses2bits(band: usize, lm: i32, pulses: usize) -> i32 {
    if pulses == 0 {
        return 0;
    }
    i32::from(cache_for(band, (lm + 1) as usize)[pulses]) + 1
}

pub fn init_caps(cap: &mut [i32; NB_EBANDS], lm: usize, channels: usize) {
    for (i, slot) in cap.iter_mut().enumerate() {
        let n = band_width(i) << lm;
        *slot = ((i32::from(CACHE_CAPS[NB_EBANDS * (2 * lm + channels - 1) + i]) + 64)
            * channels as i32
            * n)
            >> 2;
    }
}

pub struct Allocation {
    pub pulses: [i32; NB_EBANDS],
    pub fine_quant: [i32; NB_EBANDS],
    pub fine_priority: [i32; NB_EBANDS],
    pub intensity: usize,
    pub dual_stereo: bool,
    pub balance: i32,
    pub coded_bands: usize,
}

struct Interp<'a> {
    start: usize,
    end: usize,
    skip_start: usize,
    bits1: &'a [i32; NB_EBANDS],
    bits2: &'a [i32; NB_EBANDS],
    thresh: &'a [i32; NB_EBANDS],
    cap: &'a [i32; NB_EBANDS],
    skip_rsv: i32,
    intensity_rsv: i32,
    dual_stereo_rsv: i32,
    channels: usize,
    lm: usize,
}

fn interp_bits2pulses(p: &Interp, mut total: i32, rd: &mut RangeDecoder) -> Allocation {
    let (start, end, c, lm) = (p.start, p.end, p.channels as i32, p.lm);
    let alloc_floor = c << BITRES;
    let stereo = i32::from(c > 1);
    let log_m = (lm as i32) << BITRES;
    let mut out = Allocation {
        pulses: [0; NB_EBANDS],
        fine_quant: [0; NB_EBANDS],
        fine_priority: [0; NB_EBANDS],
        intensity: 0,
        dual_stereo: false,
        balance: 0,
        coded_bands: 0,
    };
    let bits = &mut out.pulses;

    let (mut lo, mut hi) = (0i32, 1 << ALLOC_STEPS);
    for _ in 0..ALLOC_STEPS {
        let mid = (lo + hi) >> 1;
        let mut psum = 0;
        let mut done = false;
        for j in (start..end).rev() {
            let tmp = p.bits1[j] + ((mid * p.bits2[j]) >> ALLOC_STEPS);
            if tmp >= p.thresh[j] || done {
                done = true;
                psum += tmp.min(p.cap[j]);
            } else if tmp >= alloc_floor {
                psum += alloc_floor;
            }
        }
        if psum > total {
            hi = mid;
        } else {
            lo = mid;
        }
    }
    let mut psum = 0;
    let mut done = false;
    for j in (start..end).rev() {
        let mut tmp = p.bits1[j] + ((lo * p.bits2[j]) >> ALLOC_STEPS);
        if tmp < p.thresh[j] && !done {
            tmp = if tmp >= alloc_floor { alloc_floor } else { 0 };
        } else {
            done = true;
        }
        tmp = tmp.min(p.cap[j]);
        bits[j] = tmp;
        psum += tmp;
    }

    let mut intensity_rsv = p.intensity_rsv;
    let mut coded_bands = end;
    loop {
        let j = coded_bands - 1;
        if j <= p.skip_start {
            total += p.skip_rsv;
            break;
        }
        let mut left = total - psum;
        let span = i32::from(EBAND_5MS[coded_bands] - EBAND_5MS[start]);
        let percoeff = left / span;
        left -= span * percoeff;
        let rem = (left - i32::from(EBAND_5MS[j] - EBAND_5MS[start])).max(0);
        let width = i32::from(EBAND_5MS[coded_bands] - EBAND_5MS[j]);
        let mut band_bits = bits[j] + percoeff * width + rem;
        if band_bits >= p.thresh[j].max(alloc_floor + (1 << BITRES)) {
            if rd.bit_logp(1) {
                break;
            }
            psum += 1 << BITRES;
            band_bits -= 1 << BITRES;
        }
        psum -= bits[j] + intensity_rsv;
        if intensity_rsv > 0 {
            intensity_rsv = i32::from(LOG2_FRAC_TABLE[j - start]);
        }
        psum += intensity_rsv;
        if band_bits >= alloc_floor {
            psum += alloc_floor;
            bits[j] = alloc_floor;
        } else {
            bits[j] = 0;
        }
        coded_bands -= 1;
    }

    if intensity_rsv > 0 {
        out.intensity = start + rd.uint((coded_bands + 1 - start) as u32) as usize;
    } else {
        out.intensity = 0;
    }
    let mut dual_stereo_rsv = p.dual_stereo_rsv;
    if out.intensity <= start {
        total += dual_stereo_rsv;
        dual_stereo_rsv = 0;
    }
    out.dual_stereo = dual_stereo_rsv > 0 && rd.bit_logp(1);

    let bits = &mut out.pulses;
    let span = i32::from(EBAND_5MS[coded_bands] - EBAND_5MS[start]);
    let mut left = total - psum;
    let percoeff = left / span;
    left -= span * percoeff;
    for j in start..coded_bands {
        bits[j] += percoeff * band_width(j);
    }
    for j in start..coded_bands {
        let tmp = left.min(band_width(j));
        bits[j] += tmp;
        left -= tmp;
    }

    let ebits = &mut out.fine_quant;
    let fine_priority = &mut out.fine_priority;
    let mut balance = 0i32;
    let mut j = start;
    while j < coded_bands {
        let n0 = band_width(j);
        let n = n0 << lm;
        let bit = bits[j] + balance;
        let mut excess;
        if n > 1 {
            excess = (bit - p.cap[j]).max(0);
            bits[j] = bit - excess;
            let den = c * n + i32::from(c == 2 && n > 2 && !out.dual_stereo && j < out.intensity);
            let nclogn = den * (i32::from(LOG_N[j]) + log_m);
            let mut offset = (nclogn >> 1) - den * FINE_OFFSET;
            if n == 2 {
                offset += den << BITRES >> 2;
            }
            if bits[j] + offset < (den * 2) << BITRES {
                offset += nclogn >> 2;
            } else if bits[j] + offset < (den * 3) << BITRES {
                offset += nclogn >> 3;
            }
            ebits[j] = (bits[j] + offset + (den << (BITRES - 1))).max(0);
            ebits[j] = (ebits[j] / den) >> BITRES;
            if c * ebits[j] > (bits[j] >> BITRES) {
                ebits[j] = bits[j] >> stereo >> BITRES;
            }
            ebits[j] = ebits[j].min(MAX_FINE_BITS);
            fine_priority[j] = i32::from(ebits[j] * (den << BITRES) >= bits[j] + offset);
            bits[j] -= (c * ebits[j]) << BITRES;
        } else {
            excess = (bit - (c << BITRES)).max(0);
            bits[j] = bit - excess;
            ebits[j] = 0;
            fine_priority[j] = 1;
        }
        if excess > 0 {
            let extra_fine = (excess >> (stereo + BITRES as i32)).min(MAX_FINE_BITS - ebits[j]);
            ebits[j] += extra_fine;
            let extra_bits = (extra_fine * c) << BITRES;
            fine_priority[j] = i32::from(extra_bits >= excess - balance);
            excess -= extra_bits;
        }
        balance = excess;
        j += 1;
    }
    out.balance = balance;
    while j < end {
        ebits[j] = bits[j] >> stereo >> BITRES;
        bits[j] = 0;
        fine_priority[j] = i32::from(ebits[j] < 1);
        j += 1;
    }
    out.coded_bands = coded_bands;
    out
}

#[allow(clippy::too_many_arguments)]
pub fn compute_allocation(
    start: usize,
    end: usize,
    offsets: &[i32; NB_EBANDS],
    cap: &[i32; NB_EBANDS],
    alloc_trim: i32,
    total: i32,
    channels: usize,
    lm: usize,
    rd: &mut RangeDecoder,
) -> Allocation {
    let c = channels as i32;
    let mut total = total.max(0);
    let skip_rsv = if total >= 1 << BITRES { 1 << BITRES } else { 0 };
    total -= skip_rsv;
    let mut intensity_rsv = 0;
    let mut dual_stereo_rsv = 0;
    if channels == 2 {
        intensity_rsv = i32::from(LOG2_FRAC_TABLE[end - start]);
        if intensity_rsv > total {
            intensity_rsv = 0;
        } else {
            total -= intensity_rsv;
            dual_stereo_rsv = if total >= 1 << BITRES { 1 << BITRES } else { 0 };
            total -= dual_stereo_rsv;
        }
    }
    let mut thresh = [0i32; NB_EBANDS];
    let mut trim_offset = [0i32; NB_EBANDS];
    for j in start..end {
        thresh[j] = (c << BITRES).max(((3 * band_width(j)) << lm << BITRES) >> 4);
        trim_offset[j] = (c
            * band_width(j)
            * (alloc_trim - 5 - lm as i32)
            * (end - j - 1) as i32
            * (1 << (lm as i32 + BITRES as i32)))
            >> 6;
        if band_width(j) << lm == 1 {
            trim_offset[j] -= c << BITRES;
        }
    }
    let vector = |idx: usize, j: usize| -> i32 { i32::from(BAND_ALLOCATION[idx * NB_EBANDS + j]) };
    let mut lo = 1usize;
    let mut hi = NB_ALLOC_VECTORS - 1;
    loop {
        let mut done = false;
        let mut psum = 0;
        let mid = (lo + hi) >> 1;
        for j in (start..end).rev() {
            let mut bitsj = (c * band_width(j) * vector(mid, j)) << lm >> 2;
            if bitsj > 0 {
                bitsj = (bitsj + trim_offset[j]).max(0);
            }
            bitsj += offsets[j];
            if bitsj >= thresh[j] || done {
                done = true;
                psum += bitsj.min(cap[j]);
            } else if bitsj >= c << BITRES {
                psum += c << BITRES;
            }
        }
        if psum > total {
            hi = mid - 1;
        } else {
            lo = mid + 1;
        }
        if lo > hi {
            break;
        }
    }
    hi = lo;
    lo -= 1;
    let mut bits1 = [0i32; NB_EBANDS];
    let mut bits2 = [0i32; NB_EBANDS];
    let mut skip_start = start;
    for j in start..end {
        let mut bits1j = (c * band_width(j) * vector(lo, j)) << lm >> 2;
        let mut bits2j = if hi >= NB_ALLOC_VECTORS {
            cap[j]
        } else {
            (c * band_width(j) * vector(hi, j)) << lm >> 2
        };
        if bits1j > 0 {
            bits1j = (bits1j + trim_offset[j]).max(0);
        }
        if bits2j > 0 {
            bits2j = (bits2j + trim_offset[j]).max(0);
        }
        if lo > 0 {
            bits1j += offsets[j];
        }
        bits2j += offsets[j];
        if offsets[j] > 0 {
            skip_start = j;
        }
        bits2j = (bits2j - bits1j).max(0);
        bits1[j] = bits1j;
        bits2[j] = bits2j;
    }
    let p = Interp {
        start,
        end,
        skip_start,
        bits1: &bits1,
        bits2: &bits2,
        thresh: &thresh,
        cap,
        skip_rsv,
        intensity_rsv,
        dual_stereo_rsv,
        channels,
        lm,
    };
    interp_bits2pulses(&p, total, rd)
}
