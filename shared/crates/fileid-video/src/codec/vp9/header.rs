//! VP9 frame headers: the uncompressed header, the compressed header's probability updates and tile layout.

#![allow(clippy::needless_range_loop)]

use super::bool_decoder::BoolDecoder;
use super::tables::{DEFAULT_COEF_PROBS, INV_MAP_TABLE};
use crate::bits::BitReader;
use crate::{Codec, Error, Result};

const SYNC_CODE: u32 = 0x49_83_42;
const MAX_SEGMENTS: usize = 8;
const SEG_LVL_ALT_Q: usize = 0;
const SEG_LVL_ALT_LF: usize = 1;
const SEG_LVL_SKIP: usize = 3;
const FEATURE_BITS: [u32; 4] = [8, 6, 2, 0];
const FEATURE_MAX: [i32; 4] = [255, 63, 3, 0];
const FEATURE_SIGNED: [bool; 4] = [true, true, false, false];
const DIFF_UPDATE_PROB: u8 = 252;

#[derive(Clone, Debug, Default)]
pub struct Segmentation {
    pub enabled: bool,
    pub update_map: bool,
    pub tree_probs: [u8; 7],
    pub abs_delta: bool,
    feature_enabled: [[bool; 4]; MAX_SEGMENTS],
    feature_data: [[i32; 4]; MAX_SEGMENTS],
}

impl Segmentation {
    fn active(&self, segment: usize, feature: usize) -> bool {
        self.enabled && self.feature_enabled[segment][feature]
    }

    pub fn skip(&self, segment: usize) -> bool {
        self.active(segment, SEG_LVL_SKIP)
    }

    pub fn qindex(&self, segment: usize, base: i32) -> i32 {
        if !self.active(segment, SEG_LVL_ALT_Q) {
            return base;
        }
        let data = self.feature_data[segment][SEG_LVL_ALT_Q];
        (if self.abs_delta { data } else { base + data }).clamp(0, 255)
    }

    pub fn filter_level(&self, segment: usize, base: i32) -> i32 {
        if !self.active(segment, SEG_LVL_ALT_LF) {
            return base;
        }
        let data = self.feature_data[segment][SEG_LVL_ALT_LF];
        (if self.abs_delta { data } else { base + data }).clamp(0, 63)
    }
}

#[derive(Clone, Debug)]
pub struct LoopFilter {
    pub level: i32,
    pub sharpness: i32,
    pub delta_enabled: bool,
    pub ref_deltas: [i32; 4],
    pub mode_deltas: [i32; 2],
}

#[derive(Clone, Debug)]
pub struct FrameHeader {
    pub key_frame: bool,
    pub intra_only: bool,
    pub show_frame: bool,
    pub bit_depth: u32,
    pub width: u32,
    pub height: u32,
    pub loop_filter: LoopFilter,
    pub base_q_index: i32,
    pub y_dc_delta: i32,
    pub uv_dc_delta: i32,
    pub uv_ac_delta: i32,
    pub lossless: bool,
    pub segmentation: Segmentation,
    pub log2_tile_cols: u32,
    pub log2_tile_rows: u32,
    pub compressed_size: usize,
    pub uncompressed_size: usize,
}

impl FrameHeader {
    pub fn mi_cols(&self) -> usize {
        (self.width as usize).div_ceil(8)
    }

    pub fn mi_rows(&self) -> usize {
        (self.height as usize).div_ceil(8)
    }
}

pub fn is_key_frame(data: &[u8]) -> Option<bool> {
    let mut bits = BitReader::new(data);
    if bits.bits(2).ok()? != 2 {
        return None;
    }
    let low = bits.bit().ok()?;
    let high = bits.bit().ok()?;
    if low | high << 1 == 3 {
        bits.bit().ok()?;
    }
    if bits.bit().ok()? == 1 {
        return Some(false);
    }
    Some(bits.bit().ok()? == 0)
}

/// Whether the frame is an intra-only frame (a hidden non-key frame that predicts only from itself).
pub fn is_intra_only(data: &[u8]) -> bool {
    let mut bits = BitReader::new(data);
    let flags = (|| -> Result<bool> {
        if bits.bits(2)? != 2 {
            return Ok(false);
        }
        let low = bits.bit()?;
        let high = bits.bit()?;
        if low | high << 1 == 3 {
            bits.bit()?;
        }
        let show_existing = bits.bit()? == 1;
        let non_key = bits.bit()? == 1;
        let show_frame = bits.bit()? == 1;
        bits.bit()?;
        Ok(!show_existing && non_key && !show_frame && bits.bit()? == 1)
    })();
    flags.unwrap_or(false)
}

fn unsupported() -> Error {
    Error::Unsupported { codec: Codec::Vp9 }
}

fn signed_literal(bits: &mut BitReader, width: u32) -> Result<i32> {
    let magnitude = bits.bits(width)? as i32;
    Ok(if bits.bit()? == 1 {
        -magnitude
    } else {
        magnitude
    })
}

fn delta_q(bits: &mut BitReader) -> Result<i32> {
    if bits.bit()? == 1 {
        signed_literal(bits, 4)
    } else {
        Ok(0)
    }
}

fn frame_size(bits: &mut BitReader) -> Result<(u32, u32)> {
    let width = bits.bits(16)? + 1;
    let height = bits.bits(16)? + 1;
    crate::limits::check_dimensions(width, height)?;
    if bits.bit()? == 1 {
        bits.skip(32)?;
    }
    Ok((width, height))
}

fn read_segmentation(bits: &mut BitReader) -> Result<Segmentation> {
    let mut seg = Segmentation {
        enabled: bits.bit()? == 1,
        ..Segmentation::default()
    };
    if !seg.enabled {
        return Ok(seg);
    }
    seg.update_map = bits.bit()? == 1;
    if seg.update_map {
        for prob in &mut seg.tree_probs {
            *prob = if bits.bit()? == 1 {
                bits.bits(8)? as u8
            } else {
                255
            };
        }
        if bits.bit()? == 1 {
            for _ in 0..3 {
                if bits.bit()? == 1 {
                    bits.skip(8)?;
                }
            }
        }
    }
    if bits.bit()? == 1 {
        seg.abs_delta = bits.bit()? == 1;
        for segment in 0..MAX_SEGMENTS {
            for feature in 0..4 {
                if bits.bit()? == 0 {
                    continue;
                }
                seg.feature_enabled[segment][feature] = true;
                let raw = bits.bits(FEATURE_BITS[feature])? as i32;
                let mut value = raw.min(FEATURE_MAX[feature]);
                if FEATURE_SIGNED[feature] && bits.bit()? == 1 {
                    value = -value;
                }
                seg.feature_data[segment][feature] = value;
            }
        }
    }
    Ok(seg)
}

fn read_loop_filter(bits: &mut BitReader) -> Result<LoopFilter> {
    let mut lf = LoopFilter {
        level: bits.bits(6)? as i32,
        sharpness: bits.bits(3)? as i32,
        delta_enabled: false,
        ref_deltas: [1, 0, -1, -1],
        mode_deltas: [0, 0],
    };
    lf.delta_enabled = bits.bit()? == 1;
    if lf.delta_enabled && bits.bit()? == 1 {
        for delta in lf.ref_deltas.iter_mut().chain(lf.mode_deltas.iter_mut()) {
            if bits.bit()? == 1 {
                *delta = signed_literal(bits, 6)?;
            }
        }
    }
    Ok(lf)
}

/// Parses the uncompressed header of a key frame or an intra-only frame. Inter frames, hidden references
/// shown later and the 4:4:4, 4:2:2, 4:4:0 and 12-bit variants are refused.
pub fn parse(data: &[u8]) -> Result<FrameHeader> {
    let mut bits = BitReader::new(data);
    if bits.bits(2)? != 2 {
        return Err(Error::Malformed("VP9 frame marker"));
    }
    let low = bits.bit()?;
    let high = bits.bit()?;
    let mut profile = low | high << 1;
    if profile == 3 {
        profile += bits.bit()?;
    }
    if profile == 1 || profile == 3 {
        return Err(unsupported());
    }
    if bits.bit()? == 1 {
        return Err(Error::Malformed("VP9 show-existing-frame has no picture"));
    }
    let key_frame = bits.bit()? == 0;
    let show_frame = bits.bit()? == 1;
    let error_resilient = bits.bit()? == 1;
    let mut intra_only = false;
    let mut reset_frame_context = 0;
    if !key_frame {
        intra_only = !show_frame && bits.bit()? == 1;
        if !error_resilient {
            reset_frame_context = bits.bits(2)?;
        }
        if !intra_only {
            return Err(unsupported());
        }
    }

    let mut bit_depth = 8;
    if key_frame || intra_only {
        if bits.bits(24)? != SYNC_CODE {
            return Err(Error::Malformed("VP9 sync code"));
        }
        if key_frame || profile > 0 {
            if profile == 2 {
                bit_depth = if bits.bit()? == 1 { 12 } else { 10 };
            }
            let color_space = bits.bits(3)?;
            if color_space == 7 {
                return Err(unsupported());
            }
            bits.bit()?;
        }
        if !key_frame {
            bits.skip(8)?;
        }
    }
    if bit_depth == 12 {
        return Err(unsupported());
    }
    let (width, height) = frame_size(&mut bits)?;

    if !error_resilient {
        bits.skip(2)?;
    }
    let frame_context_idx = bits.bits(2)?;
    if !key_frame && !error_resilient && reset_frame_context < 2 {
        return Err(Error::Malformed(
            "VP9 intra-only frame continues the entropy state of earlier frames",
        ));
    }
    if !key_frame && !error_resilient && reset_frame_context == 2 && frame_context_idx != 0 {
        return Err(Error::Malformed(
            "VP9 intra-only frame continues the entropy state of earlier frames",
        ));
    }

    let loop_filter = read_loop_filter(&mut bits)?;
    let base_q_index = bits.bits(8)? as i32;
    let y_dc_delta = delta_q(&mut bits)?;
    let uv_dc_delta = delta_q(&mut bits)?;
    let uv_ac_delta = delta_q(&mut bits)?;
    let lossless = base_q_index == 0 && y_dc_delta == 0 && uv_dc_delta == 0 && uv_ac_delta == 0;
    let segmentation = read_segmentation(&mut bits)?;

    let sb_cols = (width as usize).div_ceil(8).div_ceil(8);
    let mut min_log2 = 0;
    while (64 << min_log2) < sb_cols {
        min_log2 += 1;
    }
    let mut max_log2 = 1;
    while (sb_cols >> max_log2) >= 4 {
        max_log2 += 1;
    }
    max_log2 -= 1;
    let mut log2_tile_cols = min_log2;
    while log2_tile_cols < max_log2 && bits.bit()? == 1 {
        log2_tile_cols += 1;
    }
    let mut log2_tile_rows = bits.bit()?;
    if log2_tile_rows == 1 {
        log2_tile_rows += bits.bit()?;
    }
    let compressed_size = bits.bits(16)? as usize;
    if compressed_size == 0 {
        return Err(Error::Malformed("VP9 compressed header size is zero"));
    }
    let uncompressed_size = bits.position().div_ceil(8);
    Ok(FrameHeader {
        key_frame,
        intra_only,
        show_frame,
        bit_depth,
        width,
        height,
        loop_filter,
        base_q_index,
        y_dc_delta,
        uv_dc_delta,
        uv_ac_delta,
        lossless,
        segmentation,
        log2_tile_cols: log2_tile_cols as u32,
        log2_tile_rows,
        compressed_size,
        uncompressed_size,
    })
}

pub const DEFAULT_SKIP_PROBS: [u8; 3] = [192, 128, 64];
const DEFAULT_TX_8X8: [[u8; 1]; 2] = [[100], [66]];
const DEFAULT_TX_16X16: [[u8; 2]; 2] = [[20, 152], [15, 101]];
const DEFAULT_TX_32X32: [[u8; 3]; 2] = [[3, 136, 37], [5, 52, 13]];

pub type CoefProbs = [[[[[[u8; 3]; 6]; 6]; 2]; 2]; 4];

#[derive(Clone)]
pub struct Probs {
    pub coef: CoefProbs,
    pub skip: [u8; 3],
    pub tx_8x8: [[u8; 1]; 2],
    pub tx_16x16: [[u8; 2]; 2],
    pub tx_32x32: [[u8; 3]; 2],
}

impl Probs {
    pub fn defaults() -> Self {
        Self {
            coef: DEFAULT_COEF_PROBS,
            skip: DEFAULT_SKIP_PROBS,
            tx_8x8: DEFAULT_TX_8X8,
            tx_16x16: DEFAULT_TX_16X16,
            tx_32x32: DEFAULT_TX_32X32,
        }
    }
}

pub const TX_MODE_SELECT: u8 = 4;

fn inv_recenter_nonneg(v: i32, m: i32) -> i32 {
    if v > 2 * m {
        v
    } else if v & 1 == 1 {
        m - ((v + 1) >> 1)
    } else {
        m + (v >> 1)
    }
}

fn decode_term_subexp(r: &mut BoolDecoder) -> i32 {
    if !r.flag() {
        return r.literal(4) as i32;
    }
    if !r.flag() {
        return r.literal(4) as i32 + 16;
    }
    if !r.flag() {
        return r.literal(5) as i32 + 32;
    }
    let v = r.literal(7) as i32;
    64 + if v < 65 {
        v
    } else {
        (v << 1) - 65 + i32::from(r.flag())
    }
}

fn diff_update(r: &mut BoolDecoder, prob: &mut u8) -> Result<()> {
    if !r.read(DIFF_UPDATE_PROB) {
        return Ok(());
    }
    let delta = decode_term_subexp(r) as usize;
    let v = i32::from(
        *INV_MAP_TABLE
            .get(delta)
            .ok_or(Error::Malformed("VP9 probability delta"))?,
    );
    let m = i32::from(*prob) - 1;
    let updated = if (m << 1) <= 255 {
        1 + inv_recenter_nonneg(v, m)
    } else {
        255 - inv_recenter_nonneg(v, 254 - m)
    };
    *prob = u8::try_from(updated)
        .ok()
        .filter(|p| *p != 0)
        .ok_or(Error::Malformed("VP9 probability update out of range"))?;
    Ok(())
}

/// Reads the compressed header of an intra frame into `probs` and returns the transform mode.
pub fn read_compressed(data: &[u8], lossless: bool, probs: &mut Probs) -> Result<u8> {
    let mut r = BoolDecoder::new(data)?;
    let mut tx_mode = 0;
    if !lossless {
        tx_mode = r.literal(2) as u8;
        if tx_mode == 3 {
            tx_mode += u8::from(r.flag());
        }
    }
    if tx_mode == TX_MODE_SELECT {
        for ctx in 0..2 {
            diff_update(&mut r, &mut probs.tx_8x8[ctx][0])?;
        }
        for ctx in 0..2 {
            for p in &mut probs.tx_16x16[ctx] {
                diff_update(&mut r, p)?;
            }
        }
        for ctx in 0..2 {
            for p in &mut probs.tx_32x32[ctx] {
                diff_update(&mut r, p)?;
            }
        }
    }
    let largest_tx = [0, 1, 2, 3, 3][usize::from(tx_mode)];
    for tx in probs.coef.iter_mut().take(largest_tx + 1) {
        if !r.flag() {
            continue;
        }
        for plane in tx.iter_mut() {
            for reference in plane.iter_mut() {
                for (band, contexts) in reference.iter_mut().enumerate() {
                    for ctx in contexts.iter_mut().take(if band == 0 { 3 } else { 6 }) {
                        for p in ctx.iter_mut() {
                            diff_update(&mut r, p)?;
                        }
                    }
                }
            }
        }
    }
    for p in &mut probs.skip {
        diff_update(&mut r, p)?;
    }
    if r.overran() {
        return Err(Error::Truncated);
    }
    Ok(tx_mode)
}

pub fn tile_offset(index: usize, mi_count: usize, log2: u32) -> usize {
    let sb_count = mi_count.div_ceil(8);
    (((index * sb_count) >> log2) << 3).min(mi_count)
}
