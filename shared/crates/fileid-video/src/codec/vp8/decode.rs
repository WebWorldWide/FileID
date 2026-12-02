//! VP8 key-frame decoding to YUV 4:2:0 planes (RFC 6386 sections 9 to 15).

use super::bool_decoder::BoolDecoder;
use super::header::{self, KeyFrameHeader};
use super::loop_filter::{MbFilter, filter_frame};
use super::predict::{Buf, predict_block, predict_subblock};
use super::tables::*;
use super::transform::{inverse_dct, inverse_wht};
use crate::frame::{Plane, Planes};
use crate::{Error, Result};

const MAX_DECODE_PIXELS: u64 = 16 * 1024 * 1024;
const FRAME_HEADER_BYTES: usize = 10;
const PARTITION_SIZE_BYTES: usize = 3;
const NO_CONTEXT: usize = 9;

type CoeffProbs = [[[[u8; 11]; 3]; 8]; 4];

const BLOCK_Y_AFTER_Y2: usize = 0;
const BLOCK_Y2: usize = 1;
const BLOCK_CHROMA: usize = 2;
const BLOCK_Y_WITH_DC: usize = 3;

#[derive(Clone, Copy)]
struct Dequant {
    y_dc: i32,
    y_ac: i32,
    y2_dc: i32,
    y2_ac: i32,
    uv_dc: i32,
    uv_ac: i32,
}

fn dequant_for(base: i32, h: &KeyFrameHeader) -> Dequant {
    let q = &h.quantizers;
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

fn read_tree(d: &mut BoolDecoder<'_>, tree: &[i8], probs: &[u8]) -> u8 {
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

struct Contexts {
    above: Vec<[u8; 9]>,
    left: [u8; 9],
}

const Y_CTX: [usize; 16] = [0, 1, 2, 3, 0, 1, 2, 3, 0, 1, 2, 3, 0, 1, 2, 3];
const Y_CTX_LEFT: [usize; 16] = [0, 0, 0, 0, 1, 1, 1, 1, 2, 2, 2, 2, 3, 3, 3, 3];

struct MbCoeffs {
    blocks: [[i16; 16]; 25],
    nonzero: [bool; 25],
    any: bool,
}

#[allow(clippy::too_many_arguments)]
fn read_mb_tokens(
    d: &mut BoolDecoder<'_>,
    probs: &CoeffProbs,
    ctx: &mut Contexts,
    mbx: usize,
    has_y2: bool,
    dq: &Dequant,
) -> MbCoeffs {
    let mut mb = MbCoeffs {
        blocks: [[0; 16]; 25],
        nonzero: [false; 25],
        any: false,
    };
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

fn add_residual(buf: &mut Buf, x: usize, y: usize, residual: &[i16; 16]) {
    for r in 0..4 {
        let at = buf.at(x, y + r);
        for c in 0..4 {
            let v = i32::from(buf.data[at + c]) + i32::from(residual[r * 4 + c]);
            buf.data[at + c] = v.clamp(0, 255) as u8;
        }
    }
}

fn implied_bmode(ymode: u8) -> u8 {
    match ymode {
        V_PRED => B_VE_PRED,
        H_PRED => B_HE_PRED,
        TM_PRED => B_TM_PRED,
        _ => B_DC_PRED,
    }
}

fn mb_filter_level(h: &KeyFrameHeader, segment: usize, ymode: u8) -> u8 {
    let mut level = i32::from(h.loop_filter.level);
    if h.segmentation.enabled {
        let v = h.segmentation.filter_level[segment];
        level = if h.segmentation.absolute_values {
            v
        } else {
            level + v
        };
        level = level.clamp(0, 63);
    }
    level += h.loop_filter.ref_deltas[0];
    if ymode == B_PRED {
        level += h.loop_filter.mode_deltas[0];
    }
    level.clamp(0, 63) as u8
}

pub fn decode(data: &[u8]) -> Result<Planes> {
    let tag = header::parse_tag(data)?;
    if !tag.key_frame {
        return Err(Error::Malformed("VP8 frame is not a key frame"));
    }
    let dims = header::parse_dimensions(data)?;
    let (width, height) = (dims.width as usize, dims.height as usize);
    if (width as u64) * (height as u64) > MAX_DECODE_PIXELS {
        return Err(Error::LimitExceeded("VP8 decode size"));
    }
    let first_end = FRAME_HEADER_BYTES
        .checked_add(tag.first_partition_size)
        .filter(|e| *e <= data.len())
        .ok_or(Error::Truncated)?;
    let mut d = BoolDecoder::new(&data[FRAME_HEADER_BYTES..first_end]);
    let h = header::read_key_frame_header(&mut d);
    let mut probs: CoeffProbs = DEFAULT_COEFF_PROBS;
    for (i, band) in COEFF_UPDATE_PROBS.iter().enumerate() {
        for (j, ctxs) in band.iter().enumerate() {
            for (k, nodes) in ctxs.iter().enumerate() {
                for (t, &update) in nodes.iter().enumerate() {
                    if d.read_bool(update) {
                        probs[i][j][k][t] = d.read_literal(8) as u8;
                    }
                }
            }
        }
    }
    let skip_prob = d.read_flag().then(|| d.read_literal(8) as u8);
    if d.ran_past_end() {
        return Err(Error::Truncated);
    }

    let sizes_at = first_end;
    let table = PARTITION_SIZE_BYTES * (h.partition_count - 1);
    let mut start = sizes_at
        .checked_add(table)
        .filter(|s| *s <= data.len())
        .ok_or(Error::Truncated)?;
    let mut partitions = Vec::with_capacity(h.partition_count);
    for p in 0..h.partition_count {
        let end = if p + 1 == h.partition_count {
            data.len()
        } else {
            let raw = &data[sizes_at + p * PARTITION_SIZE_BYTES..][..PARTITION_SIZE_BYTES];
            let size = usize::from(raw[0]) | usize::from(raw[1]) << 8 | usize::from(raw[2]) << 16;
            start.saturating_add(size).min(data.len())
        };
        partitions.push(BoolDecoder::new(&data[start..end]));
        start = end;
    }

    let (mb_cols, mb_rows) = (width.div_ceil(16), height.div_ceil(16));
    let mut planes = [
        Buf::new(mb_cols * 16, mb_rows * 16),
        Buf::new(mb_cols * 8, mb_rows * 8),
        Buf::new(mb_cols * 8, mb_rows * 8),
    ];
    let seg_dq: Vec<Dequant> = (0..4)
        .map(|s| {
            let base = if h.segmentation.enabled {
                let v = h.segmentation.quantizer[s];
                if h.segmentation.absolute_values {
                    v
                } else {
                    h.quantizers.y_ac + v
                }
            } else {
                h.quantizers.y_ac
            };
            dequant_for(base.clamp(0, 127), &h)
        })
        .collect();

    let mut ctx = Contexts {
        above: vec![[0; 9]; mb_cols],
        left: [0; 9],
    };
    let mut above_modes = vec![[B_DC_PRED; 4]; mb_cols];
    let mut filters = vec![MbFilter::default(); mb_cols * mb_rows];

    for mby in 0..mb_rows {
        ctx.left = [0; 9];
        let mut left_modes = [B_DC_PRED; 4];
        let part = mby % h.partition_count;
        for mbx in 0..mb_cols {
            let segment = if h.segmentation.update_map {
                read_tree(&mut d, &SEGMENT_TREE, &h.segmentation.tree_probs) as usize
            } else {
                0
            };
            let skip = skip_prob.is_some_and(|p| d.read_bool(p));
            let ymode = read_tree(&mut d, &KF_YMODE_TREE, &KF_YMODE_PROB);
            let mut bmodes = [B_DC_PRED; 16];
            if ymode == B_PRED {
                for i in 0..16 {
                    let a = if i < 4 {
                        above_modes[mbx][i]
                    } else {
                        bmodes[i - 4]
                    };
                    let l = if i % 4 == 0 {
                        left_modes[i / 4]
                    } else {
                        bmodes[i - 1]
                    };
                    bmodes[i] = read_tree(
                        &mut d,
                        &BMODE_TREE,
                        &KF_BMODE_PROB[usize::from(a)][usize::from(l)],
                    );
                }
            } else {
                bmodes = [implied_bmode(ymode); 16];
            }
            for i in 0..4 {
                above_modes[mbx][i] = bmodes[12 + i];
                left_modes[i] = bmodes[i * 4 + 3];
            }
            let uv_mode = read_tree(&mut d, &UV_MODE_TREE, &KF_UV_MODE_PROB);
            if d.ran_past_end() {
                return Err(Error::Truncated);
            }

            let has_y2 = ymode != B_PRED;
            let mut mb = MbCoeffs {
                blocks: [[0; 16]; 25],
                nonzero: [false; 25],
                any: false,
            };
            if skip {
                let keep = if has_y2 { 0 } else { NO_CONTEXT - 1 };
                for i in 0..NO_CONTEXT - 1 {
                    ctx.above[mbx][i] = 0;
                    ctx.left[i] = 0;
                }
                if has_y2 {
                    ctx.above[mbx][8] = 0;
                    ctx.left[8] = 0;
                }
                let _ = keep;
            } else {
                mb = read_mb_tokens(
                    &mut partitions[part],
                    &probs,
                    &mut ctx,
                    mbx,
                    has_y2,
                    &seg_dq[segment],
                );
            }

            if has_y2 && !skip && mb.nonzero.iter().any(|n| *n) {
                let out = inverse_wht(&mb.blocks[24]);
                for (i, v) in out.iter().enumerate() {
                    mb.blocks[i][0] = *v;
                }
            }
            let all_y = !skip;

            let (x, y) = (mbx * 16, mby * 16);
            let have = (mby > 0, mbx > 0);
            if has_y2 {
                predict_block(&mut planes[0], x, y, 16, ymode, have);
                if all_y {
                    for (i, block) in mb.blocks.iter().take(16).enumerate() {
                        let residual = inverse_dct(block);
                        add_residual(&mut planes[0], x + (i % 4) * 4, y + (i / 4) * 4, &residual);
                    }
                }
            } else {
                let above_right = above_right_of(&planes[0], x, y, mbx == mb_cols - 1);
                for (i, &bmode) in bmodes.iter().enumerate() {
                    let (bx, by) = (x + (i % 4) * 4, y + (i / 4) * 4);
                    let e = subblock_edges(&planes[0], bx, by, i, &above_right);
                    let pred = predict_subblock(&e, bmode);
                    for (r, row) in pred.iter().enumerate() {
                        let at = planes[0].at(bx, by + r);
                        planes[0].data[at..at + 4].copy_from_slice(row);
                    }
                    if mb.nonzero[i] {
                        add_residual(&mut planes[0], bx, by, &inverse_dct(&mb.blocks[i]));
                    }
                }
            }
            for p in 0..2 {
                let (cx, cy) = (mbx * 8, mby * 8);
                predict_block(&mut planes[1 + p], cx, cy, 8, uv_mode, have);
                for i in 0..4 {
                    let b = 16 + p * 4 + i;
                    if mb.nonzero[b] {
                        add_residual(
                            &mut planes[1 + p],
                            cx + (i & 1) * 4,
                            cy + (i >> 1) * 4,
                            &inverse_dct(&mb.blocks[b]),
                        );
                    }
                }
            }
            filters[mby * mb_cols + mbx] = MbFilter {
                level: mb_filter_level(&h, segment, ymode),
                inner_edges: mb.any || ymode == B_PRED,
            };
        }
    }

    if h.loop_filter.level > 0 {
        filter_frame(
            &mut planes,
            mb_cols,
            mb_rows,
            &filters,
            h.loop_filter.simple,
            h.loop_filter.sharpness,
        );
    }
    Ok(crop(&planes, width, height))
}

fn above_right_of(y: &Buf, x: usize, mby_y: usize, last_column: bool) -> [u8; 4] {
    if mby_y == 0 {
        return [127; 4];
    }
    if last_column {
        return [y.data[y.at(x + 15, mby_y - 1)]; 4];
    }
    let at = y.at(x + 16, mby_y - 1);
    [y.data[at], y.data[at + 1], y.data[at + 2], y.data[at + 3]]
}

fn subblock_edges(y: &Buf, bx: usize, by: usize, index: usize, above_right: &[u8; 4]) -> [u8; 13] {
    let mut e = [0u8; 13];
    let here = y.at(bx, by);
    for j in 0..4 {
        e[3 - j] = y.data[here + j * y.stride - 1];
    }
    e[4] = y.data[here - y.stride - 1];
    for j in 0..4 {
        e[5 + j] = y.data[here - y.stride + j];
    }
    if index % 4 == 3 {
        e[9..13].copy_from_slice(above_right);
    } else {
        for j in 0..4 {
            e[9 + j] = y.data[here - y.stride + 4 + j];
        }
    }
    e
}

fn crop(planes: &[Buf; 3], width: usize, height: usize) -> Planes {
    let make = |buf: &Buf, w: usize, h: usize| {
        let mut data = Vec::with_capacity(w * h);
        for row in 0..h {
            data.extend_from_slice(buf.row(0, row, w));
        }
        Plane {
            width: w,
            height: h,
            stride: w,
            data,
        }
    };
    let (cw, ch) = (width.div_ceil(2), height.div_ceil(2));
    Planes {
        width: width as u32,
        height: height as u32,
        planes: vec![
            make(&planes[0], width, height),
            make(&planes[1], cw, ch),
            make(&planes[2], cw, ch),
        ],
    }
}
