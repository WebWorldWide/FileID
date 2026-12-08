//! Inter-frame macroblock modes and motion vectors (RFC 6386 sections 16 and 17).

use super::bool_decoder::BoolDecoder;
use super::inter_tables::*;
use super::tokens::read_tree;

pub const INTRA_FRAME: u8 = 0;
pub const LAST_FRAME: u8 = 1;
pub const GOLDEN_FRAME: u8 = 2;
pub const ALTREF_FRAME: u8 = 3;

/// A motion vector in 1/8 luma pixels; luma vectors are always even (quarter-pixel precision).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Mv {
    pub row: i32,
    pub col: i32,
}

impl Mv {
    fn is_zero(self) -> bool {
        self == Mv::default()
    }

    fn negated(self) -> Self {
        Self {
            row: -self.row,
            col: -self.col,
        }
    }

    fn plus(self, other: Mv) -> Self {
        Self {
            row: self.row + other.row,
            col: self.col + other.col,
        }
    }
}

#[derive(Clone, Copy)]
pub struct MbInfo {
    pub ref_frame: u8,
    pub ymode: u8,
    pub mv: Mv,
    pub bmv: [Mv; 16],
}

impl Default for MbInfo {
    fn default() -> Self {
        Self {
            ref_frame: INTRA_FRAME,
            ymode: 0,
            mv: Mv::default(),
            bmv: [Mv::default(); 16],
        }
    }
}

/// Mode information for a frame with one extra column and row of intra macroblocks that stand in
/// for neighbours outside the picture.
pub struct MbGrid {
    stride: usize,
    infos: Vec<MbInfo>,
}

impl MbGrid {
    pub fn new(mb_cols: usize, mb_rows: usize) -> Self {
        let stride = mb_cols + 1;
        Self {
            stride,
            infos: vec![MbInfo::default(); stride * (mb_rows + 1)],
        }
    }

    fn index(&self, mbx: usize, mby: usize) -> usize {
        (mby + 1) * self.stride + mbx + 1
    }

    pub fn set(&mut self, mbx: usize, mby: usize, info: MbInfo) {
        let i = self.index(mbx, mby);
        self.infos[i] = info;
    }
}

pub struct Frame<'a> {
    pub mb_cols: usize,
    pub mb_rows: usize,
    pub sign_bias: [bool; 4],
    pub mv_probs: &'a [[u8; MV_PROB_COUNT]; 2],
}

fn read_component(d: &mut BoolDecoder<'_>, p: &[u8; MV_PROB_COUNT]) -> i32 {
    let magnitude = if d.read_bool(p[MV_IS_SHORT]) {
        let mut x = 0;
        for i in (0..3).chain((4..MV_LONG_BITS).rev()) {
            x += i32::from(d.read_bool(p[MV_LONG + i])) << i;
        }
        if x & 0xFFF0 == 0 || d.read_bool(p[MV_LONG + 3]) {
            x += 8;
        }
        x
    } else {
        i32::from(read_tree(d, &SMALL_MV_TREE, &p[MV_SHORT..]))
    };
    if magnitude != 0 && d.read_bool(p[MV_SIGN]) {
        -magnitude
    } else {
        magnitude
    }
}

fn read_mv(d: &mut BoolDecoder<'_>, probs: &[[u8; MV_PROB_COUNT]; 2]) -> Mv {
    let row = read_component(d, &probs[0]) * 2;
    let col = read_component(d, &probs[1]) * 2;
    Mv { row, col }
}

struct Bounds {
    min_col: i32,
    max_col: i32,
    min_row: i32,
    max_row: i32,
}

impl Bounds {
    const MARGIN: i32 = 16 << 3;

    fn new(f: &Frame<'_>, mbx: usize, mby: usize) -> Self {
        let (mbx, mby) = (mbx as i32, mby as i32);
        Self {
            min_col: -(mbx << 7) - Self::MARGIN,
            max_col: ((f.mb_cols as i32 - 1 - mbx) << 7) + Self::MARGIN,
            min_row: -(mby << 7) - Self::MARGIN,
            max_row: ((f.mb_rows as i32 - 1 - mby) << 7) + Self::MARGIN,
        }
    }

    fn clamp(&self, mv: Mv) -> Mv {
        Mv {
            row: mv.row.clamp(self.min_row, self.max_row),
            col: mv.col.clamp(self.min_col, self.max_col),
        }
    }
}

struct NearMvs {
    best: Mv,
    nearest: Mv,
    near: Mv,
    counts: [usize; 4],
}

impl MbGrid {
    fn find_near_mvs(&self, f: &Frame<'_>, mbx: usize, mby: usize, ref_frame: u8) -> NearMvs {
        let here = self.index(mbx, mby);
        let above = &self.infos[here - self.stride];
        let left = &self.infos[here - 1];
        let above_left = &self.infos[here - self.stride - 1];
        let mut mvs = [Mv::default(); 4];
        let mut counts = [0usize; 4];
        let mut slot = 0;
        for (neighbour, weight) in [(above, 2), (left, 2), (above_left, 1)] {
            if neighbour.ref_frame == INTRA_FRAME {
                continue;
            }
            if neighbour.mv.is_zero() {
                counts[0] += weight;
                continue;
            }
            let mut mv = neighbour.mv;
            if f.sign_bias[usize::from(neighbour.ref_frame)] != f.sign_bias[usize::from(ref_frame)]
            {
                mv = mv.negated();
            }
            if mv != mvs[slot] {
                slot += 1;
                mvs[slot] = mv;
            }
            counts[slot] += weight;
        }
        if counts[3] > 0 && mvs[slot] == mvs[1] {
            counts[1] += 1;
        }
        counts[3] = [(above, 2), (left, 2), (above_left, 1)]
            .iter()
            .filter(|(n, _)| n.ymode == SPLIT_MV)
            .map(|(_, w)| w)
            .sum();
        if counts[2] > counts[1] {
            counts.swap(1, 2);
            mvs.swap(1, 2);
        }
        if counts[1] >= counts[0] {
            mvs[0] = mvs[1];
        }
        let bounds = Bounds::new(f, mbx, mby);
        NearMvs {
            best: bounds.clamp(mvs[0]),
            nearest: bounds.clamp(mvs[1]),
            near: bounds.clamp(mvs[2]),
            counts,
        }
    }

    fn read_split(
        &self,
        d: &mut BoolDecoder<'_>,
        f: &Frame<'_>,
        mbx: usize,
        mby: usize,
        best: Mv,
    ) -> [Mv; 16] {
        let here = self.index(mbx, mby);
        let above_mb = &self.infos[here - self.stride];
        let left_mb = &self.infos[here - 1];
        let split = usize::from(read_tree(d, &SPLIT_TREE, &SPLIT_PROBS));
        let layout = &SPLIT_LAYOUT[split];
        let mut bmv = [Mv::default(); 16];
        for part in 0..SPLIT_PARTS[split] {
            let first = layout
                .iter()
                .position(|&p| usize::from(p) == part)
                .unwrap_or(0);
            let left = if first & 3 == 0 {
                left_mb.bmv[first + 3]
            } else {
                bmv[first - 1]
            };
            let above = if first < 4 {
                above_mb.bmv[first + 12]
            } else {
                bmv[first - 4]
            };
            let context = if left == above {
                if left.is_zero() { 4 } else { 3 }
            } else if above.is_zero() {
                2
            } else if left.is_zero() {
                1
            } else {
                0
            };
            let mv = match read_tree(d, &SUB_MV_TREE, &SUB_MV_PROBS[context]) {
                LEFT_4X4 => left,
                ABOVE_4X4 => above,
                ZERO_4X4 => Mv::default(),
                _ => read_mv(d, f.mv_probs).plus(best),
            };
            for (block, &p) in bmv.iter_mut().zip(layout) {
                if usize::from(p) == part {
                    *block = mv;
                }
            }
        }
        bmv
    }

    /// Reads the reference-frame-relative mode and vectors of an inter macroblock.
    pub fn read_inter(
        &self,
        d: &mut BoolDecoder<'_>,
        f: &Frame<'_>,
        mbx: usize,
        mby: usize,
        ref_frame: u8,
    ) -> MbInfo {
        let near = self.find_near_mvs(f, mbx, mby, ref_frame);
        let p = |i: usize| MODE_CONTEXTS[near.counts[i].min(5)][i];
        let mut info = MbInfo {
            ref_frame,
            ymode: ZERO_MV,
            ..MbInfo::default()
        };
        if d.read_bool(p(0)) {
            if !d.read_bool(p(1)) {
                info.ymode = NEAREST_MV;
                info.mv = near.nearest;
            } else if !d.read_bool(p(2)) {
                info.ymode = NEAR_MV;
                info.mv = near.near;
            } else if !d.read_bool(p(3)) {
                info.ymode = NEW_MV;
                info.mv = read_mv(d, f.mv_probs).plus(near.best);
            } else {
                info.ymode = SPLIT_MV;
                info.bmv = self.read_split(d, f, mbx, mby, near.best);
                info.mv = info.bmv[15];
                return info;
            }
        }
        info.bmv = [info.mv; 16];
        info
    }
}
