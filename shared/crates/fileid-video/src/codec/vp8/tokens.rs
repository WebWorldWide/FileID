//! VP8 residual tokens: probabilities, contexts, dequantisation (RFC 6386 sections 13 and 14).

use super::bool_decoder::BoolDecoder;
use super::header::Quantizers;
use super::tables::*;

pub const NO_CONTEXT: usize = 9;

pub type CoeffProbs = [[[[u8; 11]; 3]; 8]; 4];

const BLOCK_Y_AFTER_Y2: usize = 0;
const BLOCK_Y2: usize = 1;
const BLOCK_CHROMA: usize = 2;
const BLOCK_Y_WITH_DC: usize = 3;

#[derive(Clone, Copy)]
pub struct Dequant {
    y_dc: i32,
    y_ac: i32,
    y2_dc: i32,
    y2_ac: i32,
    uv_dc: i32,
    uv_ac: i32,
}

pub fn dequant_for(base: i32, q: &Quantizers) -> Dequant {
    let idx = |delta: i32| (base + delta).clamp(0, 127) as usize;
    Dequant {
        y_dc: DC_QLOOKUP[idx(q.y_dc_delta)],
        y_ac: AC_QLOOKUP[idx(0)],
        y2_dc: DC_QLOOKUP[idx(q.y2_dc_delta)] * 2,
        y2_ac: (AC_QLOOKUP[idx(q.y2_ac_delta)] * 155 / 100).max(8),
        uv_dc: DC_QLOOKUP[idx(q.uv_dc_delta)].min(132),
        uv_ac: AC_QLOOKUP[idx(q.uv_ac_delta)],
    }
}

pub fn read_tree(d: &mut BoolDecoder<'_>, tree: &[i8], probs: &[u8]) -> u8 {
    let mut i = 0usize;
    loop {
        let next = tree[i + usize::from(d.read_bool(probs[i >> 1]))];
        if next <= 0 {
            return (-next) as u8;
        }
        i = next as usize;
    }
}

fn read_extra(d: &mut BoolDecoder<'_>, probs: &[u8]) -> i32 {
    probs
        .iter()
        .fold(0, |acc, &p| acc * 2 + i32::from(d.read_bool(p)))
}

/// Decodes one block's tokens into `out` (dequantised, natural order) and returns the end position.
fn read_block(
    d: &mut BoolDecoder<'_>,
    probs: &[[[u8; 11]; 3]; 8],
    mut ctx: usize,
    first: usize,
    dc_factor: i32,
    ac_factor: i32,
    out: &mut [i16; 16],
) -> usize {
    let mut i = first;
    let mut after_zero = false;
    while i < 16 {
        let p = &probs[COEFF_BANDS[i]][ctx];
        if !after_zero && !d.read_bool(p[0]) {
            return i;
        }
        if !d.read_bool(p[1]) {
            ctx = 0;
            after_zero = true;
            i += 1;
            continue;
        }
        let value = if !d.read_bool(p[2]) {
            ctx = 1;
            1
        } else {
            ctx = 2;
            if !d.read_bool(p[3]) {
                if !d.read_bool(p[4]) {
                    2
                } else {
                    3 + i32::from(d.read_bool(p[5]))
                }
            } else if !d.read_bool(p[6]) {
                if !d.read_bool(p[7]) {
                    5 + read_extra(d, &PCAT1)
                } else {
                    7 + read_extra(d, &PCAT2)
                }
            } else {
                let high = d.read_bool(p[8]);
                let low = d.read_bool(p[9 + usize::from(high)]);
                match (high, low) {
                    (false, false) => 11 + read_extra(d, &PCAT3),
                    (false, true) => 19 + read_extra(d, &PCAT4),
                    (true, false) => 35 + read_extra(d, &PCAT5),
                    (true, true) => 67 + read_extra(d, &PCAT6),
                }
            }
        };
        let value = if d.read_flag() { -value } else { value };
        let factor = if i == 0 { dc_factor } else { ac_factor };
        out[ZIGZAG[i]] = value.wrapping_mul(factor) as i16;
        after_zero = false;
        i += 1;
    }
    16
}

pub struct Contexts {
    pub above: Vec<[u8; 9]>,
    pub left: [u8; 9],
}

const Y_CTX: [usize; 16] = [0, 1, 2, 3, 0, 1, 2, 3, 0, 1, 2, 3, 0, 1, 2, 3];
const Y_CTX_LEFT: [usize; 16] = [0, 0, 0, 0, 1, 1, 1, 1, 2, 2, 2, 2, 3, 3, 3, 3];

pub struct MbCoeffs {
    pub blocks: [[i16; 16]; 25],
    pub nonzero: [bool; 25],
    pub any: bool,
}

impl MbCoeffs {
    pub fn empty() -> Self {
        Self {
            blocks: [[0; 16]; 25],
            nonzero: [false; 25],
            any: false,
        }
    }
}

/// Clears the token contexts a macroblock without coded coefficients leaves behind. The Y2 context
/// is only touched when the macroblock has a Y2 block.
pub fn reset_contexts(ctx: &mut Contexts, mbx: usize, has_y2: bool) {
    let kept = if has_y2 { NO_CONTEXT } else { NO_CONTEXT - 1 };
    ctx.above[mbx][..kept].fill(0);
    ctx.left[..kept].fill(0);
}

#[allow(clippy::too_many_arguments)]
pub fn read_mb_tokens(
    d: &mut BoolDecoder<'_>,
    probs: &CoeffProbs,
    ctx: &mut Contexts,
    mbx: usize,
    has_y2: bool,
    dq: &Dequant,
) -> MbCoeffs {
    let mut mb = MbCoeffs::empty();
    let above = &mut ctx.above[mbx];
    let left = &mut ctx.left;
    let mut run = |d: &mut BoolDecoder<'_>,
                   mb: &mut MbCoeffs,
                   index: usize,
                   kind: usize,
                   a: usize,
                   l: usize,
                   dc: i32,
                   ac: i32| {
        let first = usize::from(kind == BLOCK_Y_AFTER_Y2);
        let c = usize::from(above[a] + left[l]);
        let end = read_block(d, &probs[kind], c, first, dc, ac, &mut mb.blocks[index]);
        let has = end > first;
        above[a] = u8::from(has);
        left[l] = u8::from(has);
        mb.nonzero[index] = has;
        mb.any |= has;
    };
    let y_kind = if has_y2 {
        run(d, &mut mb, 24, BLOCK_Y2, 8, 8, dq.y2_dc, dq.y2_ac);
        BLOCK_Y_AFTER_Y2
    } else {
        BLOCK_Y_WITH_DC
    };
    for i in 0..16 {
        run(
            d,
            &mut mb,
            i,
            y_kind,
            Y_CTX[i],
            Y_CTX_LEFT[i],
            dq.y_dc,
            dq.y_ac,
        );
    }
    for plane in 0..2 {
        for i in 0..4 {
            let (a, l) = (4 + plane * 2 + (i & 1), 4 + plane * 2 + (i >> 1));
            run(
                d,
                &mut mb,
                16 + plane * 4 + i,
                BLOCK_CHROMA,
                a,
                l,
                dq.uv_dc,
                dq.uv_ac,
            );
        }
    }
    mb
}
