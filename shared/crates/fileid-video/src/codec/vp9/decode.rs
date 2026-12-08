//! VP9 intra-frame decoding: tiles, partitions, mode info, coefficient tokens and reconstruction.

use super::blocks::*;
use super::bool_decoder::BoolDecoder;
use super::header::{self, FrameHeader, Probs, TX_MODE_SELECT};
use super::loop_filter;
use super::predict::{self, Edges};
use super::tables::*;
use super::transform;
use crate::{Error, Result};

const SB_MI: usize = 8;

#[derive(Clone, Copy, Default)]
pub struct Mi {
    pub sb_type: u8,
    pub tx: u8,
    pub skip: bool,
    pub segment: u8,
    pub sub_modes: [u8; 4],
}

pub struct Picture {
    pub width: u32,
    pub height: u32,
    pub bit_depth: u32,
    /// Y, U and V at their cropped sizes, one sample per `u16`, rows packed without padding.
    pub planes: [Vec<u16>; 3],
}

struct PlaneBuf {
    data: Vec<u16>,
    stride: usize,
    ss_x: usize,
    ss_y: usize,
}

struct Tile<'a> {
    reader: BoolDecoder<'a>,
    mi_col_start: usize,
    left_nz: [[u8; 16]; 3],
    left_part: [u8; 8],
}

struct Decoder<'a> {
    hdr: &'a FrameHeader,
    probs: Probs,
    tx_mode: u8,
    mi_rows: usize,
    mi_cols: usize,
    planes: [PlaneBuf; 3],
    mi: Vec<Mi>,
    above_nz: [Vec<u8>; 3],
    above_part: Vec<u8>,
    dequant: [[[i32; 2]; 2]; 8],
    coefs: Vec<i32>,
    cat6: &'static [u8],
}

pub fn decode(data: &[u8]) -> Result<Picture> {
    let hdr = header::parse(data)?;
    let compressed_end = hdr.uncompressed_size + hdr.compressed_size;
    if compressed_end > data.len() {
        return Err(Error::Truncated);
    }
    let mut probs = Probs::defaults();
    let tx_mode = header::read_compressed(
        &data[hdr.uncompressed_size..compressed_end],
        hdr.lossless,
        &mut probs,
    )?;
    let mut decoder = Decoder::new(&hdr, probs, tx_mode);
    decoder.decode_tiles(&data[compressed_end..])?;
    if hdr.loop_filter.level > 0 {
        decoder.filter();
    }
    Ok(decoder.into_picture())
}

fn scan_tables(tx: usize, tx_type: u8) -> (&'static [u16], &'static [u16]) {
    match (tx, tx_type) {
        (0, 1) => (&ROW_SCAN_4X4, &ROW_SCAN_4X4_NEIGHBORS),
        (0, 2) => (&COL_SCAN_4X4, &COL_SCAN_4X4_NEIGHBORS),
        (0, _) => (&DEFAULT_SCAN_4X4, &DEFAULT_SCAN_4X4_NEIGHBORS),
        (1, 1) => (&ROW_SCAN_8X8, &ROW_SCAN_8X8_NEIGHBORS),
        (1, 2) => (&COL_SCAN_8X8, &COL_SCAN_8X8_NEIGHBORS),
        (1, _) => (&DEFAULT_SCAN_8X8, &DEFAULT_SCAN_8X8_NEIGHBORS),
        (2, 1) => (&ROW_SCAN_16X16, &ROW_SCAN_16X16_NEIGHBORS),
        (2, 2) => (&COL_SCAN_16X16, &COL_SCAN_16X16_NEIGHBORS),
        (2, _) => (&DEFAULT_SCAN_16X16, &DEFAULT_SCAN_16X16_NEIGHBORS),
        _ => (&DEFAULT_SCAN_32X32, &DEFAULT_SCAN_32X32_NEIGHBORS),
    }
}

const CAT_PROBS: [&[u8]; 5] = [
    &[159],
    &[165, 145],
    &[173, 148, 140],
    &[176, 155, 140, 135],
    &[180, 157, 141, 134, 130],
];
const CAT_BASE: [i64; 6] = [5, 7, 11, 19, 35, 67];
const CAT6_PROBS_8: [u8; 14] = [
    254, 254, 254, 252, 249, 243, 230, 196, 177, 153, 140, 133, 130, 129,
];

impl<'a> Decoder<'a> {
    fn new(hdr: &'a FrameHeader, probs: Probs, tx_mode: u8) -> Self {
        let mi_cols = hdr.mi_cols();
        let mi_rows = hdr.mi_rows();
        let aligned_cols = mi_cols.div_ceil(SB_MI) * SB_MI;
        let aligned_rows = mi_rows.div_ceil(SB_MI) * SB_MI;
        let plane = |ss: usize| PlaneBuf {
            data: vec![0; ((aligned_cols * 8) >> ss) * ((aligned_rows * 8) >> ss)],
            stride: (aligned_cols * 8) >> ss,
            ss_x: ss,
            ss_y: ss,
        };
        let depth_index = usize::from(hdr.bit_depth == 10);
        let mut dequant = [[[0i32; 2]; 2]; 8];
        for (segment, entry) in dequant.iter_mut().enumerate() {
            let q = hdr.segmentation.qindex(segment, hdr.base_q_index);
            let lookup = |table: &[[i16; 256]; 3], delta: i32| {
                i32::from(table[depth_index][(q + delta).clamp(0, 255) as usize])
            };
            entry[0] = [lookup(&DC_QLOOKUP, hdr.y_dc_delta), lookup(&AC_QLOOKUP, 0)];
            entry[1] = [
                lookup(&DC_QLOOKUP, hdr.uv_dc_delta),
                lookup(&AC_QLOOKUP, hdr.uv_ac_delta),
            ];
        }
        let cat6: &'static [u8] = if hdr.bit_depth == 10 {
            &CAT6_PROB_HIGH12[2..]
        } else {
            &CAT6_PROBS_8
        };
        Self {
            hdr,
            probs,
            tx_mode,
            mi_rows,
            mi_cols,
            planes: [plane(0), plane(1), plane(1)],
            mi: vec![Mi::default(); mi_rows * mi_cols],
            above_nz: [
                vec![0; aligned_cols * 2 + 16],
                vec![0; aligned_cols * 2 + 16],
                vec![0; aligned_cols * 2 + 16],
            ],
            above_part: vec![0; aligned_cols + 8],
            dequant,
            coefs: vec![0; 32 * 32],
            cat6,
        }
    }

    fn decode_tiles(&mut self, mut data: &[u8]) -> Result<()> {
        let tile_cols = 1usize << self.hdr.log2_tile_cols;
        let tile_rows = 1usize << self.hdr.log2_tile_rows;
        for tile_row in 0..tile_rows {
            let row_start = header::tile_offset(tile_row, self.mi_rows, self.hdr.log2_tile_rows);
            let row_end = header::tile_offset(tile_row + 1, self.mi_rows, self.hdr.log2_tile_rows);
            for tile_col in 0..tile_cols {
                let last = tile_row == tile_rows - 1 && tile_col == tile_cols - 1;
                let size = if last {
                    data.len()
                } else {
                    let prefix = data.get(..4).ok_or(Error::Truncated)?;
                    let size =
                        u32::from_be_bytes([prefix[0], prefix[1], prefix[2], prefix[3]]) as usize;
                    data = &data[4..];
                    size
                };
                if size == 0 || size > data.len() {
                    return Err(Error::Malformed("VP9 tile size"));
                }
                let (tile_data, rest) = data.split_at(size);
                data = rest;
                let col_start =
                    header::tile_offset(tile_col, self.mi_cols, self.hdr.log2_tile_cols);
                let col_end =
                    header::tile_offset(tile_col + 1, self.mi_cols, self.hdr.log2_tile_cols);
                let mut tile = Tile {
                    reader: BoolDecoder::new(tile_data)?,
                    mi_col_start: col_start,
                    left_nz: [[0; 16]; 3],
                    left_part: [0; 8],
                };
                for mi_row in (row_start..row_end).step_by(SB_MI) {
                    tile.left_nz = [[0; 16]; 3];
                    tile.left_part = [0; 8];
                    for mi_col in (col_start..col_end).step_by(SB_MI) {
                        self.partition(&mut tile, mi_row, mi_col, BLOCK_64X64, 3)?;
                    }
                }
                if tile.reader.overran() {
                    return Err(Error::Truncated);
                }
            }
        }
        Ok(())
    }

    fn partition(
        &mut self,
        tile: &mut Tile,
        mi_row: usize,
        mi_col: usize,
        bsize: u8,
        n8_log2: usize,
    ) -> Result<()> {
        if mi_row >= self.mi_rows || mi_col >= self.mi_cols {
            return Ok(());
        }
        let blocks = 1usize << n8_log2;
        let half = blocks >> 1;
        let has_rows = mi_row + half < self.mi_rows;
        let has_cols = mi_col + half < self.mi_cols;
        let above = (self.above_part[mi_col] >> n8_log2) & 1;
        let left = (tile.left_part[mi_row & 7] >> n8_log2) & 1;
        let ctx = usize::from(left * 2 + above) + n8_log2 * 4;
        let probs = &KF_PARTITION_PROBS[ctx];
        let partition = if has_rows && has_cols {
            tile.reader.tree(&PARTITION_TREE, probs)
        } else if has_cols {
            if tile.reader.read(probs[1]) {
                PARTITION_SPLIT
            } else {
                PARTITION_HORZ
            }
        } else if has_rows {
            if tile.reader.read(probs[2]) {
                PARTITION_SPLIT
            } else {
                PARTITION_VERT
            }
        } else {
            PARTITION_SPLIT
        };
        let subsize = SUBSIZE[partition][usize::from(bsize)];
        if half == 0 {
            self.block(tile, mi_row, mi_col, subsize)?;
        } else {
            match partition {
                PARTITION_NONE => self.block(tile, mi_row, mi_col, subsize)?,
                PARTITION_HORZ => {
                    self.block(tile, mi_row, mi_col, subsize)?;
                    if has_rows {
                        self.block(tile, mi_row + half, mi_col, subsize)?;
                    }
                }
                PARTITION_VERT => {
                    self.block(tile, mi_row, mi_col, subsize)?;
                    if has_cols {
                        self.block(tile, mi_row, mi_col + half, subsize)?;
                    }
                }
                _ => {
                    for (dr, dc) in [(0, 0), (0, half), (half, 0), (half, half)] {
                        self.partition(tile, mi_row + dr, mi_col + dc, subsize, n8_log2 - 1)?;
                    }
                }
            }
        }
        if bsize >= BLOCK_8X8 && (bsize == BLOCK_8X8 || partition != PARTITION_SPLIT) {
            let (above_bits, left_bits) = PARTITION_CONTEXT[usize::from(subsize)];
            self.above_part[mi_col..mi_col + blocks].fill(above_bits);
            let left_start = mi_row & 7;
            tile.left_part[left_start..left_start + blocks].fill(left_bits);
        }
        Ok(())
    }

    fn neighbour(&self, mi_row: usize, mi_col: usize, tile: &Tile, above: bool) -> Option<Mi> {
        if above {
            (mi_row > 0).then(|| self.mi[(mi_row - 1) * self.mi_cols + mi_col])
        } else {
            (mi_col > tile.mi_col_start).then(|| self.mi[mi_row * self.mi_cols + mi_col - 1])
        }
    }

    fn read_segment_id(&self, reader: &mut BoolDecoder) -> u8 {
        let probs = &self.hdr.segmentation.tree_probs;
        let b0 = usize::from(reader.read(probs[0]));
        let b1 = usize::from(reader.read(probs[1 + b0]));
        let b2 = usize::from(reader.read(probs[3 + 2 * b0 + b1]));
        (b0 * 4 + b1 * 2 + b2) as u8
    }

    fn read_tx_size(
        &self,
        reader: &mut BoolDecoder,
        bsize: u8,
        above: &Option<Mi>,
        left: &Option<Mi>,
    ) -> u8 {
        let max_tx = MAX_TX[usize::from(bsize)];
        if self.tx_mode == TX_MODE_SELECT && bsize >= BLOCK_8X8 {
            let from = |neighbour: &Option<Mi>| match neighbour {
                Some(mi) if !mi.skip => mi.tx,
                _ => max_tx,
            };
            let mut above_ctx = from(above);
            let mut left_ctx = from(left);
            if left.is_none() {
                left_ctx = above_ctx;
            }
            if above.is_none() {
                above_ctx = left_ctx;
            }
            let ctx = usize::from(above_ctx + left_ctx > max_tx);
            let mut probs = [0u8; 3];
            match max_tx {
                1 => probs[..1].copy_from_slice(&self.probs.tx_8x8[ctx]),
                2 => probs[..2].copy_from_slice(&self.probs.tx_16x16[ctx]),
                _ => probs.copy_from_slice(&self.probs.tx_32x32[ctx]),
            }
            let mut tx = u8::from(reader.read(probs[0]));
            if tx != 0 && max_tx >= 2 {
                tx += u8::from(reader.read(probs[1]));
                if tx != 1 && max_tx >= 3 {
                    tx += u8::from(reader.read(probs[2]));
                }
            }
            tx
        } else {
            max_tx.min([0, 1, 2, 3, 3][usize::from(self.tx_mode)])
        }
    }

    fn block(&mut self, tile: &mut Tile, mi_row: usize, mi_col: usize, bsize: u8) -> Result<()> {
        if bsize == INVALID {
            return Err(Error::Malformed("VP9 partition produced no block"));
        }
        let b = usize::from(bsize);
        let bw8 = usize::from(NUM_8X8_WIDE[b]);
        let bh8 = usize::from(NUM_8X8_HIGH[b]);
        let above = self.neighbour(mi_row, mi_col, tile, true);
        let left = self.neighbour(mi_row, mi_col, tile, false);
        let seg = &self.hdr.segmentation;

        let segment = if seg.enabled && seg.update_map {
            self.read_segment_id(&mut tile.reader)
        } else {
            0
        };
        let skip = if seg.skip(usize::from(segment)) {
            true
        } else {
            let ctx = usize::from(above.is_some_and(|m| m.skip))
                + usize::from(left.is_some_and(|m| m.skip));
            tile.reader.read(self.probs.skip[ctx])
        };
        let tx = self.read_tx_size(&mut tile.reader, bsize, &above, &left);

        let mode_probs = |above_mode: u8, left_mode: u8| {
            &KF_Y_MODE_PROB[usize::from(above_mode)][usize::from(left_mode)]
        };
        let above_mode = |i: usize| above.map_or(predict::DC_PRED, |m| m.sub_modes[i]);
        let left_mode = |i: usize| left.map_or(predict::DC_PRED, |m| m.sub_modes[i]);
        let mut sub_modes = [0u8; 4];
        match bsize {
            0 => {
                for i in 0..4 {
                    let a = if i < 2 {
                        above_mode(i + 2)
                    } else {
                        sub_modes[i - 2]
                    };
                    let l = if i & 1 == 0 {
                        left_mode(i + 1)
                    } else {
                        sub_modes[i - 1]
                    };
                    sub_modes[i] = tile.reader.tree(&INTRA_MODE_TREE, mode_probs(a, l)) as u8;
                }
            }
            1 => {
                for i in 0..2 {
                    let l = if i == 0 { left_mode(1) } else { sub_modes[0] };
                    let m = tile
                        .reader
                        .tree(&INTRA_MODE_TREE, mode_probs(above_mode(i + 2), l))
                        as u8;
                    sub_modes[i] = m;
                    sub_modes[i + 2] = m;
                }
            }
            2 => {
                for i in 0..2 {
                    let a = if i == 0 { above_mode(2) } else { sub_modes[0] };
                    let m = tile
                        .reader
                        .tree(&INTRA_MODE_TREE, mode_probs(a, left_mode(i * 2 + 1)))
                        as u8;
                    sub_modes[i * 2] = m;
                    sub_modes[i * 2 + 1] = m;
                }
            }
            _ => {
                let m = tile
                    .reader
                    .tree(&INTRA_MODE_TREE, mode_probs(above_mode(2), left_mode(1)))
                    as u8;
                sub_modes = [m; 4];
            }
        }
        let mode = sub_modes[3];
        let uv_mode =
            tile.reader
                .tree(&INTRA_MODE_TREE, &KF_UV_MODE_PROB[usize::from(mode)]) as u8;

        let info = Mi {
            sb_type: bsize,
            tx,
            skip,
            segment,
            sub_modes,
        };
        let rows = bh8.min(self.mi_rows - mi_row);
        let cols = bw8.min(self.mi_cols - mi_col);
        for r in 0..rows {
            let start = (mi_row + r) * self.mi_cols + mi_col;
            self.mi[start..start + cols].fill(info);
        }

        for plane in 0..3 {
            let (ss_x, ss_y) = (self.planes[plane].ss_x, self.planes[plane].ss_y);
            let n4_w = (bw8 * 2) >> ss_x;
            let n4_h = (bh8 * 2) >> ss_y;
            let above_start = (mi_col * 2) >> ss_x;
            let left_start = ((mi_row & 7) * 2) >> ss_y;
            if skip {
                self.above_nz[plane][above_start..above_start + n4_w].fill(0);
                tile.left_nz[plane][left_start..left_start + n4_h].fill(0);
            }
            let tx_size = if plane == 0 {
                tx
            } else if bsize < BLOCK_8X8 {
                0
            } else {
                tx.min(UV_MAX_TX_420[b])
            };
            let step = 1usize << tx_size;
            let max_w = n4_w.min(((self.mi_cols - mi_col) * 2) >> ss_x);
            let max_h = n4_h.min(((self.mi_rows - mi_row) * 2) >> ss_y);
            for row in (0..max_h).step_by(step) {
                for col in (0..max_w).step_by(step) {
                    let plane_mode = if plane > 0 {
                        uv_mode
                    } else if bsize < BLOCK_8X8 {
                        sub_modes[(row << 1) + col]
                    } else {
                        mode
                    };
                    let x = ((mi_col * 8) >> ss_x) + col * 4;
                    let y = ((mi_row * 8) >> ss_y) + row * 4;
                    let have_left = col > 0 || left.is_some();
                    let have_above = row > 0 || above.is_some();
                    let have_right = col + step < n4_w;
                    self.predict(
                        plane,
                        plane_mode,
                        usize::from(tx_size),
                        x,
                        y,
                        have_left,
                        have_above,
                        have_right,
                    );
                    if skip {
                        continue;
                    }
                    let lossless = self.hdr.lossless;
                    let tx_type = if plane > 0 || lossless || tx_size == 3 {
                        0
                    } else {
                        INTRA_MODE_TO_TX_TYPE[usize::from(plane_mode)]
                    };
                    let (scan, neighbors) = scan_tables(
                        usize::from(tx_size),
                        if plane > 0 || lossless { 0 } else { tx_type },
                    );
                    let above_pos = above_start + col;
                    let left_pos = left_start + row;
                    let eob = self.tokens(
                        tile,
                        plane,
                        usize::from(tx_size),
                        (above_pos, left_pos),
                        (col, row, max_w, max_h),
                        usize::from(segment),
                        (scan, neighbors),
                    );
                    if eob > 0 {
                        self.reconstruct(plane, usize::from(tx_size), tx_type, x, y);
                    }
                }
            }
        }
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    fn predict(
        &mut self,
        plane: usize,
        mode: u8,
        tx: usize,
        x: usize,
        y: usize,
        have_left: bool,
        have_above: bool,
        have_right: bool,
    ) {
        let n = 4 << tx;
        let bd = self.hdr.bit_depth;
        let base = 128u16 << (bd - 8);
        let buf = &mut self.planes[plane];
        let frame_w = (self.mi_cols * 8) >> buf.ss_x;
        let frame_h = (self.mi_rows * 8) >> buf.ss_y;
        let stride = buf.stride;
        let mut edges = Edges {
            above: [0; 65],
            left: [0; 32],
            have_left,
            have_above,
        };
        if have_above {
            let row = (y - 1) * stride;
            let real_right = n == 4 && have_right;
            for i in 0..2 * n {
                let source = if i < n || real_right {
                    x + i
                } else {
                    x + n - 1
                };
                edges.above[1 + i] = buf.data[row + source.min(frame_w - 1)];
            }
            edges.above[0] = if have_left {
                buf.data[row + x - 1]
            } else {
                base + 1
            };
        } else {
            edges.above[..=2 * n].fill(base - 1);
        }
        if have_left {
            for i in 0..n {
                edges.left[i] = buf.data[(y + i).min(frame_h - 1) * stride + x - 1];
            }
        } else {
            edges.left[..n].fill(base + 1);
        }
        predict::predict(
            mode,
            tx,
            &edges,
            &mut buf.data[y * stride + x..],
            stride,
            bd,
        );
    }

    fn reconstruct(&mut self, plane: usize, tx: usize, tx_type: u8, x: usize, y: usize) {
        let n = 4 << tx;
        let bd = self.hdr.bit_depth;
        let buf = &mut self.planes[plane];
        let dst = &mut buf.data[y * buf.stride + x..];
        if self.hdr.lossless {
            transform::inverse_wht_add(&self.coefs, dst, buf.stride, bd);
        } else {
            transform::inverse_add(&self.coefs[..n * n], tx, tx_type, dst, buf.stride, bd);
        }
        self.coefs[..n * n].fill(0);
    }

    #[allow(clippy::too_many_arguments)]
    fn tokens(
        &mut self,
        tile: &mut Tile,
        plane: usize,
        tx: usize,
        (above_pos, left_pos): (usize, usize),
        (col, row, max_w, max_h): (usize, usize, usize, usize),
        segment: usize,
        (scan, neighbors): (&[u16], &[u16]),
    ) -> usize {
        let span = 1usize << tx;
        let above_nz = &mut self.above_nz[plane][above_pos..above_pos + span];
        let left_nz = &mut tile.left_nz[plane][left_pos..left_pos + span];
        let ctx = usize::from(above_nz.iter().any(|v| *v != 0))
            + usize::from(left_nz.iter().any(|v| *v != 0));
        let dq = self.dequant[segment][usize::from(plane > 0)];
        let eob = read_coefficients(
            &mut tile.reader,
            &self.probs.coef[tx][usize::from(plane > 0)][0],
            tx,
            ctx,
            scan,
            neighbors,
            dq,
            self.cat6,
            &mut self.coefs,
        );
        let coded = u8::from(eob > 0);
        for (i, flag) in above_nz.iter_mut().enumerate() {
            *flag = if col + i < max_w { coded } else { 0 };
        }
        for (i, flag) in left_nz.iter_mut().enumerate() {
            *flag = if row + i < max_h { coded } else { 0 };
        }
        eob
    }

    fn filter(&mut self) {
        let lf = &self.hdr.loop_filter;
        let scale = 1 << (lf.level >> 5);
        let mut levels = [0u8; 8];
        for (segment, level) in levels.iter_mut().enumerate() {
            let mut value = self.hdr.segmentation.filter_level(segment, lf.level);
            if lf.delta_enabled {
                value += lf.ref_deltas[0] * scale;
            }
            *level = value.clamp(0, 63) as u8;
        }
        let [y, u, v] = &mut self.planes;
        loop_filter::filter_frame(
            [
                (&mut y.data, y.stride, 0),
                (&mut u.data, u.stride, 1),
                (&mut v.data, v.stride, 1),
            ],
            &self.mi,
            (self.mi_rows, self.mi_cols),
            levels,
            lf.sharpness,
            self.hdr.bit_depth,
        );
    }

    fn into_picture(self) -> Picture {
        let (width, height) = (self.hdr.width as usize, self.hdr.height as usize);
        let crop = |buf: &PlaneBuf, w: usize, h: usize| {
            let mut out = Vec::with_capacity(w * h);
            for row in 0..h {
                out.extend_from_slice(&buf.data[row * buf.stride..row * buf.stride + w]);
            }
            out
        };
        let (cw, ch) = (width.div_ceil(2), height.div_ceil(2));
        Picture {
            width: self.hdr.width,
            height: self.hdr.height,
            bit_depth: self.hdr.bit_depth,
            planes: [
                crop(&self.planes[0], width, height),
                crop(&self.planes[1], cw, ch),
                crop(&self.planes[2], cw, ch),
            ],
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn read_coefficients(
    reader: &mut BoolDecoder,
    probs: &[[[u8; 3]; 6]; 6],
    tx: usize,
    mut ctx: usize,
    scan: &[u16],
    neighbors: &[u16],
    dq: [i32; 2],
    cat6: &[u8],
    coefs: &mut [i32],
) -> usize {
    let max_eob = 16usize << (tx * 2);
    let shift = u32::from(tx == 3);
    // Both reference decoders keep 8-bit coefficients in 16 bits, so an out-of-range value wraps.
    let wrap_16_bit = cat6.len() == CAT6_PROBS_8.len();
    let band_of = |c: usize| {
        usize::from(if tx == 0 {
            COEFBAND_TRANS_4X4[c]
        } else {
            COEFBAND_TRANS_8X8_PLUS[c]
        })
    };
    let mut cache = [0u8; 1024];
    let mut dqv = i64::from(dq[0]);
    let mut c = 0usize;
    while c < max_eob {
        let mut p = &probs[band_of(c)][ctx];
        if !reader.read(p[0]) {
            break;
        }
        while !reader.read(p[1]) {
            dqv = i64::from(dq[1]);
            cache[usize::from(scan[c])] = 0;
            c += 1;
            if c >= max_eob {
                return c;
            }
            ctx = (1
                + usize::from(cache[usize::from(neighbors[2 * c])])
                + usize::from(cache[usize::from(neighbors[2 * c + 1])]))
                >> 1;
            p = &probs[band_of(c)][ctx];
        }
        let position = usize::from(scan[c]);
        let magnitude: i64 = if !reader.read(p[2]) {
            cache[position] = 1;
            dqv >> shift
        } else {
            let pareto = &PARETO8_FULL[usize::from(p[2]) - 1];
            if reader.read(pareto[0]) {
                let value = if reader.read(pareto[3]) {
                    cache[position] = 5;
                    if reader.read(pareto[5]) {
                        if reader.read(pareto[7]) {
                            CAT_BASE[5] + read_bits(reader, cat6)
                        } else {
                            CAT_BASE[4] + read_bits(reader, CAT_PROBS[4])
                        }
                    } else if reader.read(pareto[6]) {
                        CAT_BASE[3] + read_bits(reader, CAT_PROBS[3])
                    } else {
                        CAT_BASE[2] + read_bits(reader, CAT_PROBS[2])
                    }
                } else {
                    cache[position] = 4;
                    if reader.read(pareto[4]) {
                        CAT_BASE[1] + read_bits(reader, CAT_PROBS[1])
                    } else {
                        CAT_BASE[0] + read_bits(reader, CAT_PROBS[0])
                    }
                };
                (value * dqv) >> shift
            } else if reader.read(pareto[1]) {
                cache[position] = 3;
                ((3 + i64::from(reader.read(pareto[2]))) * dqv) >> shift
            } else {
                cache[position] = 2;
                (2 * dqv) >> shift
            }
        };
        let negative = reader.flag();
        let value = if negative { -magnitude } else { magnitude };
        coefs[position] = if wrap_16_bit {
            i32::from(value as i16)
        } else {
            value as i32
        };
        c += 1;
        ctx = (1
            + usize::from(cache[usize::from(neighbors[2 * c])])
            + usize::from(cache[usize::from(neighbors[2 * c + 1])]))
            >> 1;
        dqv = i64::from(dq[1]);
    }
    c
}

fn read_bits(reader: &mut BoolDecoder, probs: &[u8]) -> i64 {
    probs
        .iter()
        .fold(0i64, |acc, p| acc << 1 | i64::from(reader.read(*p)))
}
