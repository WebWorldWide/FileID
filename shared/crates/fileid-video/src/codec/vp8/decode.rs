//! VP8 frame decoding to YUV 4:2:0 planes (RFC 6386): key frames and inter frames.

#![allow(clippy::needless_range_loop)]

use std::sync::Arc;

use super::bool_decoder::BoolDecoder;
use super::header::{self, CopySource, FrameHeader, HeaderState};
use super::inter::{self, Filter, Reference};
use super::inter_tables::*;
use super::loop_filter::{MbFilter, filter_frame};
use super::modes::{ALTREF_FRAME, GOLDEN_FRAME, INTRA_FRAME, LAST_FRAME, MbGrid, MbInfo, Mv};
use super::predict::{Buf, predict_block, predict_subblock};
use super::tables::*;
use super::tokens::{
    CoeffProbs, Contexts, Dequant, MbCoeffs, dequant_for, read_mb_tokens, read_tree, reset_contexts,
};
use super::transform::{inverse_dct, inverse_wht};
use crate::frame::{Plane, Planes};
use crate::{Error, Result};

const MAX_DECODE_PIXELS: u64 = 16 * 1024 * 1024;
const KEY_FRAME_HEADER_BYTES: usize = 10;
const INTER_FRAME_HEADER_BYTES: usize = 3;
const PARTITION_SIZE_BYTES: usize = 3;

/// Probabilities that frames inherit from their predecessors.
#[derive(Clone)]
struct Entropy {
    coeff: CoeffProbs,
    mv: [[u8; MV_PROB_COUNT]; 2],
    ymode: [u8; 4],
    uv_mode: [u8; 3],
}

impl Default for Entropy {
    fn default() -> Self {
        Self {
            coeff: DEFAULT_COEFF_PROBS,
            mv: DEFAULT_MV_PROBS,
            ymode: DEFAULT_YMODE_PROB,
            uv_mode: DEFAULT_UV_MODE_PROB,
        }
    }
}

/// A reconstructed frame, padded to whole macroblocks.
struct Picture {
    planes: [Buf; 3],
    width: usize,
    height: usize,
}

impl Picture {
    fn reference(&self, plane: usize) -> Reference<'_> {
        let shift = usize::from(plane > 0);
        Reference {
            buf: &self.planes[plane],
            width: self.width >> shift,
            height: self.height >> shift,
        }
    }
}

#[derive(Default)]
struct References {
    last: Option<Arc<Picture>>,
    golden: Option<Arc<Picture>>,
    altref: Option<Arc<Picture>>,
}

impl References {
    fn get(&self, ref_frame: u8) -> Option<&Arc<Picture>> {
        match ref_frame {
            LAST_FRAME => self.last.as_ref(),
            GOLDEN_FRAME => self.golden.as_ref(),
            _ => self.altref.as_ref(),
        }
    }
}

struct Layout {
    width: usize,
    height: usize,
    mb_cols: usize,
    mb_rows: usize,
}

/// Decodes a sequence of VP8 frames, keeping the reference pictures and probabilities between them.
#[derive(Default)]
pub struct Decoder {
    layout: Option<Layout>,
    entropy: Entropy,
    header_state: HeaderState,
    sign_bias: [bool; 4],
    segment_map: Vec<u8>,
    refs: References,
    shown: Option<Arc<Picture>>,
    max_pixels: Option<u64>,
}

fn mb_filter_level(h: &FrameHeader, segment: usize, info: &MbInfo) -> u8 {
    let lf = &h.loop_filter;
    let mut level = i32::from(lf.level);
    if h.segmentation.enabled {
        let v = h.segmentation.filter_level[segment];
        level = if h.segmentation.absolute_values {
            v
        } else {
            level + v
        };
        level = level.clamp(0, 63);
    }
    if lf.deltas_enabled {
        level += lf.ref_deltas[usize::from(info.ref_frame)];
        level += match info.ymode {
            B_PRED => lf.mode_deltas[0],
            ZERO_MV => lf.mode_deltas[1],
            NEAREST_MV | NEAR_MV | NEW_MV => lf.mode_deltas[2],
            SPLIT_MV => lf.mode_deltas[3],
            _ => 0,
        };
    }
    level.clamp(0, 63) as u8
}

fn segment_dequants(h: &FrameHeader) -> Vec<Dequant> {
    (0..4)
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
            dequant_for(base.clamp(0, 127), &h.quantizers)
        })
        .collect()
}

fn read_token_partitions<'a>(
    data: &'a [u8],
    sizes_at: usize,
    count: usize,
) -> Result<Vec<BoolDecoder<'a>>> {
    let mut start = sizes_at
        .checked_add(PARTITION_SIZE_BYTES * (count - 1))
        .filter(|s| *s <= data.len())
        .ok_or(Error::Truncated)?;
    let mut partitions = Vec::with_capacity(count);
    for p in 0..count {
        let end = if p + 1 == count {
            data.len()
        } else {
            let raw = &data[sizes_at + p * PARTITION_SIZE_BYTES..][..PARTITION_SIZE_BYTES];
            let size = usize::from(raw[0]) | usize::from(raw[1]) << 8 | usize::from(raw[2]) << 16;
            start.saturating_add(size).min(data.len())
        };
        partitions.push(BoolDecoder::new(&data[start..end]));
        start = end;
    }
    Ok(partitions)
}

fn read_probability_updates(d: &mut BoolDecoder<'_>, entropy: &mut Entropy) {
    for (i, band) in COEFF_UPDATE_PROBS.iter().enumerate() {
        for (j, ctxs) in band.iter().enumerate() {
            for (k, nodes) in ctxs.iter().enumerate() {
                for (t, &update) in nodes.iter().enumerate() {
                    if d.read_bool(update) {
                        entropy.coeff[i][j][k][t] = d.read_literal(8) as u8;
                    }
                }
            }
        }
    }
}

struct InterProbs {
    intra: u8,
    last: u8,
    golden: u8,
}

fn read_inter_probabilities(d: &mut BoolDecoder<'_>, entropy: &mut Entropy) -> InterProbs {
    let probs = InterProbs {
        intra: d.read_literal(8) as u8,
        last: d.read_literal(8) as u8,
        golden: d.read_literal(8) as u8,
    };
    if d.read_flag() {
        for p in &mut entropy.ymode {
            *p = d.read_literal(8) as u8;
        }
    }
    if d.read_flag() {
        for p in &mut entropy.uv_mode {
            *p = d.read_literal(8) as u8;
        }
    }
    for (row, update_row) in entropy.mv.iter_mut().zip(&MV_UPDATE_PROBS) {
        for (p, &update) in row.iter_mut().zip(update_row) {
            if d.read_bool(update) {
                let v = d.read_literal(7) as u8;
                *p = if v == 0 { 1 } else { v << 1 };
            }
        }
    }
    probs
}

/// Chroma vector of a whole-macroblock prediction: the luma vector halved, rounding away from zero.
fn chroma_mv(mv: Mv, full_pixel: bool) -> (i32, i32) {
    let half = |v: i32| (v + if v < 0 { -1 } else { 1 }) / 2;
    let mask = if full_pixel { !7 } else { !0 };
    (half(mv.row) & mask, half(mv.col) & mask)
}

/// Chroma vector of one 4x4 chroma block of a split macroblock: the mean of the four luma vectors
/// that cover it.
fn split_chroma_mv(bmv: &[Mv; 16], block: usize, full_pixel: bool) -> (i32, i32) {
    let first = (block >> 1) * 8 + (block & 1) * 2;
    let mean = |value: fn(&Mv) -> i32| {
        let sum: i32 = [first, first + 1, first + 4, first + 5]
            .iter()
            .map(|&i| value(&bmv[i]))
            .sum();
        let rounded = sum + if sum < 0 { -4 } else { 4 };
        (rounded / 8) & if full_pixel { !7 } else { !0 }
    };
    (mean(|m| m.row), mean(|m| m.col))
}

struct FrameCtx<'a> {
    h: &'a FrameHeader,
    version: u8,
    skip_prob: Option<u8>,
    inter: Option<InterProbs>,
    seg_dq: Vec<Dequant>,
}

impl Decoder {
    pub fn new() -> Self {
        Self::default()
    }

    /// A decoder that accepts frames up to `max_pixels` instead of the default 16 Mpx.
    pub fn with_max_pixels(max_pixels: u64) -> Self {
        Self {
            max_pixels: Some(max_pixels),
            ..Self::default()
        }
    }

    /// Decodes one compressed frame. Returns whether the frame is meant to be shown; the picture is
    /// then available from `output`.
    pub fn decode_frame(&mut self, data: &[u8]) -> Result<bool> {
        let tag = header::parse_tag(data)?;
        let header_bytes = if tag.key_frame {
            let dims = header::parse_dimensions(data)?;
            self.start_key_frame(dims.width as usize, dims.height as usize)?;
            KEY_FRAME_HEADER_BYTES
        } else {
            if self.refs.last.is_none() || self.layout.is_none() {
                return Err(Error::Malformed("VP8 inter frame without a key frame"));
            }
            INTER_FRAME_HEADER_BYTES
        };
        let first_end = header_bytes
            .checked_add(tag.first_partition_size)
            .filter(|e| *e <= data.len())
            .ok_or(Error::Truncated)?;
        let mut d = BoolDecoder::new(&data[header_bytes..first_end]);
        let h = header::read_frame_header(&mut d, tag.key_frame, &mut self.header_state);
        if !tag.key_frame {
            self.sign_bias[usize::from(GOLDEN_FRAME)] = h.references.sign_bias_golden;
            self.sign_bias[usize::from(ALTREF_FRAME)] = h.references.sign_bias_altref;
        }
        let saved = (!h.refresh_entropy).then(|| self.entropy.clone());
        read_probability_updates(&mut d, &mut self.entropy);
        let skip_prob = d.read_flag().then(|| d.read_literal(8) as u8);
        let inter = (!tag.key_frame).then(|| read_inter_probabilities(&mut d, &mut self.entropy));
        if d.ran_past_end() {
            return Err(Error::Truncated);
        }
        let mut partitions = read_token_partitions(data, first_end, h.partition_count)?;
        let ctx = FrameCtx {
            seg_dq: segment_dequants(&h),
            h: &h,
            version: tag.version,
            skip_prob,
            inter,
        };
        let picture = self.decode_macroblocks(&mut d, &mut partitions, &ctx)?;
        let picture = Arc::new(picture);
        self.update_references(&h, &picture);
        if let Some(saved) = saved {
            self.entropy = saved;
        }
        self.shown = Some(picture);
        Ok(tag.show_frame)
    }

    pub fn output(&self) -> Result<Planes> {
        let picture = self
            .shown
            .as_ref()
            .ok_or(Error::Malformed("no VP8 frame decoded"))?;
        let layout = self
            .layout
            .as_ref()
            .ok_or(Error::Malformed("no VP8 frame decoded"))?;
        Ok(crop(&picture.planes, layout.width, layout.height))
    }

    pub fn decode(&mut self, data: &[u8]) -> Result<Option<Planes>> {
        self.decode_frame(data)?.then(|| self.output()).transpose()
    }

    fn start_key_frame(&mut self, width: usize, height: usize) -> Result<()> {
        if (width as u64) * (height as u64) > self.max_pixels.unwrap_or(MAX_DECODE_PIXELS) {
            return Err(Error::LimitExceeded("VP8 decode size"));
        }
        let (mb_cols, mb_rows) = (width.div_ceil(16), height.div_ceil(16));
        let resized = self
            .layout
            .as_ref()
            .is_none_or(|l| l.mb_cols != mb_cols || l.mb_rows != mb_rows);
        if resized {
            self.segment_map = vec![0; mb_cols * mb_rows];
        }
        self.layout = Some(Layout {
            width,
            height,
            mb_cols,
            mb_rows,
        });
        self.entropy = Entropy::default();
        self.header_state = HeaderState::default();
        self.sign_bias = [false; 4];
        Ok(())
    }

    /// Applies the buffer copies, both from the references as they stood before this frame (so a
    /// golden/alternate swap works), then the refreshes with the new picture.
    fn update_references(&mut self, h: &FrameHeader, picture: &Arc<Picture>) {
        let r = &h.references;
        let (last, golden, altref) = (
            self.refs.last.clone(),
            self.refs.golden.clone(),
            self.refs.altref.clone(),
        );
        match r.copy_to_altref {
            CopySource::Last => self.refs.altref = last.clone(),
            CopySource::Other => self.refs.altref = golden.clone(),
            CopySource::None => {}
        }
        match r.copy_to_golden {
            CopySource::Last => self.refs.golden = last,
            CopySource::Other => self.refs.golden = altref,
            CopySource::None => {}
        }
        if r.refresh_golden {
            self.refs.golden = Some(picture.clone());
        }
        if r.refresh_altref {
            self.refs.altref = Some(picture.clone());
        }
        if r.refresh_last {
            self.refs.last = Some(picture.clone());
        }
    }

    fn decode_macroblocks(
        &mut self,
        d: &mut BoolDecoder<'_>,
        partitions: &mut [BoolDecoder<'_>],
        c: &FrameCtx<'_>,
    ) -> Result<Picture> {
        let layout = self
            .layout
            .as_ref()
            .ok_or(Error::Malformed("no VP8 frame decoded"))?;
        let (mb_cols, mb_rows) = (layout.mb_cols, layout.mb_rows);
        let h = c.h;
        let mut planes = [
            Buf::new(mb_cols * 16, mb_rows * 16),
            Buf::new(mb_cols * 8, mb_rows * 8),
            Buf::new(mb_cols * 8, mb_rows * 8),
        ];
        let mut tokens = Contexts {
            above: vec![[0; 9]; mb_cols],
            left: [0; 9],
        };
        let mut above_modes = vec![[B_DC_PRED; 4]; mb_cols];
        let mut filters = vec![MbFilter::default(); mb_cols * mb_rows];
        let mut grid = MbGrid::new(mb_cols, mb_rows);
        let frame = super::modes::Frame {
            mb_cols,
            mb_rows,
            sign_bias: self.sign_bias,
            mv_probs: &self.entropy.mv,
        };
        let filter = if c.version == 0 {
            Filter::SixTap
        } else {
            Filter::Bilinear
        };
        let full_pixel = c.version == 3;

        for mby in 0..mb_rows {
            tokens.left = [0; 9];
            let mut left_modes = [B_DC_PRED; 4];
            let part = mby % h.partition_count;
            for mbx in 0..mb_cols {
                let mb_index = mby * mb_cols + mbx;
                if h.segmentation.update_map {
                    self.segment_map[mb_index] =
                        read_tree(d, &SEGMENT_TREE, &h.segmentation.tree_probs);
                } else if h.key_frame {
                    self.segment_map[mb_index] = 0;
                }
                let segment = usize::from(self.segment_map[mb_index]);
                let skip = c.skip_prob.is_some_and(|p| d.read_bool(p));

                let mut info = MbInfo::default();
                let mut bmodes = [B_DC_PRED; 16];
                let mut uv_mode = DC_PRED;
                let mut ref_frame = INTRA_FRAME;
                if let Some(p) = &c.inter
                    && d.read_bool(p.intra)
                {
                    ref_frame = if d.read_bool(p.last) {
                        GOLDEN_FRAME + u8::from(d.read_bool(p.golden))
                    } else {
                        LAST_FRAME
                    };
                    info = grid.read_inter(d, &frame, mbx, mby, ref_frame);
                } else if c.inter.is_none() {
                    info.ymode = read_tree(d, &KF_YMODE_TREE, &KF_YMODE_PROB);
                    if info.ymode == B_PRED {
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
                                d,
                                &BMODE_TREE,
                                &KF_BMODE_PROB[usize::from(a)][usize::from(l)],
                            );
                        }
                    } else {
                        bmodes = [implied_bmode(info.ymode); 16];
                    }
                    uv_mode = read_tree(d, &UV_MODE_TREE, &KF_UV_MODE_PROB);
                } else {
                    info.ymode = read_tree(d, &YMODE_TREE, &self.entropy.ymode);
                    if info.ymode == B_PRED {
                        for mode in &mut bmodes {
                            *mode = read_tree(d, &BMODE_TREE, &BMODE_PROB);
                        }
                    } else {
                        bmodes = [implied_bmode(info.ymode); 16];
                    }
                    uv_mode = read_tree(d, &UV_MODE_TREE, &self.entropy.uv_mode);
                }
                for i in 0..4 {
                    above_modes[mbx][i] = bmodes[12 + i];
                    left_modes[i] = bmodes[i * 4 + 3];
                }
                if d.ran_past_end() {
                    return Err(Error::Truncated);
                }
                grid.set(mbx, mby, info);

                let has_y2 = info.ymode != B_PRED && info.ymode != SPLIT_MV;
                let mb = if skip {
                    reset_contexts(&mut tokens, mbx, has_y2);
                    MbCoeffs::empty()
                } else {
                    read_mb_tokens(
                        &mut partitions[part],
                        &self.entropy.coeff,
                        &mut tokens,
                        mbx,
                        has_y2,
                        &c.seg_dq[segment],
                    )
                };
                let mut mb = mb;
                if has_y2 && mb.nonzero.iter().any(|n| *n) {
                    let out = inverse_wht(&mb.blocks[24]);
                    for (i, v) in out.iter().enumerate() {
                        mb.blocks[i][0] = *v;
                    }
                }

                let (x, y) = (mbx * 16, mby * 16);
                let have = (mby > 0, mbx > 0);
                if ref_frame == INTRA_FRAME {
                    reconstruct_intra_luma(
                        &mut planes[0],
                        &info,
                        &bmodes,
                        &mb,
                        (x, y),
                        have,
                        mbx == mb_cols - 1,
                    );
                } else {
                    let reference = self
                        .refs
                        .get(ref_frame)
                        .ok_or(Error::Malformed("missing VP8 reference frame"))?;
                    predict_inter(
                        &mut planes,
                        reference,
                        &info,
                        (mbx, mby),
                        filter,
                        full_pixel,
                    );
                    if has_y2 {
                        for (i, block) in mb.blocks.iter().take(16).enumerate() {
                            let residual = inverse_dct(block);
                            add_residual(
                                &mut planes[0],
                                x + (i % 4) * 4,
                                y + (i / 4) * 4,
                                &residual,
                            );
                        }
                    } else {
                        for i in 0..16 {
                            if mb.nonzero[i] {
                                let residual = inverse_dct(&mb.blocks[i]);
                                add_residual(
                                    &mut planes[0],
                                    x + (i % 4) * 4,
                                    y + (i / 4) * 4,
                                    &residual,
                                );
                            }
                        }
                    }
                }
                for p in 0..2 {
                    let (cx, cy) = (mbx * 8, mby * 8);
                    if ref_frame == INTRA_FRAME {
                        predict_block(&mut planes[1 + p], cx, cy, 8, uv_mode, have);
                    }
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
                filters[mb_index] = MbFilter {
                    level: mb_filter_level(h, segment, &info),
                    inner_edges: mb.any || !has_y2,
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
                h.key_frame,
            );
        }
        Ok(Picture {
            planes,
            width: mb_cols * 16,
            height: mb_rows * 16,
        })
    }
}

fn reconstruct_intra_luma(
    plane: &mut Buf,
    info: &MbInfo,
    bmodes: &[u8; 16],
    mb: &MbCoeffs,
    (x, y): (usize, usize),
    have: (bool, bool),
    last_column: bool,
) {
    if info.ymode != B_PRED {
        predict_block(plane, x, y, 16, info.ymode, have);
        for (i, block) in mb.blocks.iter().take(16).enumerate() {
            let residual = inverse_dct(block);
            add_residual(plane, x + (i % 4) * 4, y + (i / 4) * 4, &residual);
        }
        return;
    }
    let above_right = above_right_of(plane, x, y, last_column);
    for (i, &bmode) in bmodes.iter().enumerate() {
        let (bx, by) = (x + (i % 4) * 4, y + (i / 4) * 4);
        let e = subblock_edges(plane, bx, by, i, &above_right);
        let pred = predict_subblock(&e, bmode);
        for (r, row) in pred.iter().enumerate() {
            let at = plane.at(bx, by + r);
            plane.data[at..at + 4].copy_from_slice(row);
        }
        if mb.nonzero[i] {
            add_residual(plane, bx, by, &inverse_dct(&mb.blocks[i]));
        }
    }
}

fn predict_inter(
    planes: &mut [Buf; 3],
    reference: &Picture,
    info: &MbInfo,
    (mbx, mby): (usize, usize),
    filter: Filter,
    full_pixel: bool,
) {
    let (x, y) = (mbx * 16, mby * 16);
    let luma = reference.reference(0);
    if info.ymode == SPLIT_MV {
        for (i, mv) in info.bmv.iter().enumerate() {
            let (bx, by) = (x + (i % 4) * 4, y + (i / 4) * 4);
            inter::predict(&luma, &mut planes[0], bx, by, 4, 4, mv.row, mv.col, filter);
        }
        for p in 1..3 {
            let chroma = reference.reference(p);
            for i in 0..4 {
                let (row, col) = split_chroma_mv(&info.bmv, i, full_pixel);
                let (bx, by) = (mbx * 8 + (i & 1) * 4, mby * 8 + (i >> 1) * 4);
                inter::predict(&chroma, &mut planes[p], bx, by, 4, 4, row, col, filter);
            }
        }
        return;
    }
    inter::predict(
        &luma,
        &mut planes[0],
        x,
        y,
        16,
        16,
        info.mv.row,
        info.mv.col,
        filter,
    );
    let (row, col) = chroma_mv(info.mv, full_pixel);
    for p in 1..3 {
        let chroma = reference.reference(p);
        inter::predict(
            &chroma,
            &mut planes[p],
            mbx * 8,
            mby * 8,
            8,
            8,
            row,
            col,
            filter,
        );
    }
}

pub fn decode(data: &[u8]) -> Result<Planes> {
    if !header::parse_tag(data)?.key_frame {
        return Err(Error::Malformed("VP8 frame is not a key frame"));
    }
    let mut decoder = Decoder::new();
    decoder.decode_frame(data)?;
    decoder.output()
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
