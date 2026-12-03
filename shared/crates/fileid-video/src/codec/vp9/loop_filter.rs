//! The VP9 in-loop deblocking filter, applied to a whole frame after reconstruction.

use super::blocks::{BLOCK_8X8, UV_MAX_TX_420};
use super::decode::Mi;

const SB_MI: usize = 8;

#[derive(Clone, Copy, Default)]
struct Thresholds {
    mblim: i32,
    lim: i32,
    hev: i32,
}

fn thresholds(sharpness: i32, shift: u32) -> [Thresholds; 64] {
    let mut table = [Thresholds::default(); 64];
    for (level, entry) in table.iter_mut().enumerate() {
        let level = level as i32;
        let mut inside = level >> (i32::from(sharpness > 0) + i32::from(sharpness > 4));
        if sharpness > 0 && inside > 9 - sharpness {
            inside = 9 - sharpness;
        }
        inside = inside.max(1);
        *entry = Thresholds {
            mblim: (2 * (level + 2) + inside) << shift,
            lim: inside << shift,
            hev: (level >> 4) << shift,
        };
    }
    table
}

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Four,
    Eight,
    Sixteen,
}

struct Filter {
    shift: u32,
}

impl Filter {
    fn clamp_signed(&self, v: i32) -> i32 {
        v.clamp(-128 << self.shift, (128 << self.shift) - 1)
    }

    fn line(&self, buf: &mut [u16], pos: usize, step: usize, kind: Kind, t: &Thresholds) {
        let (reach, taps) = if kind == Kind::Sixteen {
            (8, 16)
        } else {
            (4, 8)
        };
        let start = pos - reach * step;
        let mut v = [0i32; 16];
        for (i, slot) in v.iter_mut().enumerate().take(taps) {
            *slot = i32::from(buf[start + i * step]);
        }
        let (p, q) = (reach - 1, reach);
        let at = |i: usize| v[i];
        let (p3, p2, p1, p0) = (at(p - 3), at(p - 2), at(p - 1), at(p));
        let (q0, q1, q2, q3) = (at(q), at(q + 1), at(q + 2), at(q + 3));
        let exceeds = (p3 - p2).abs() > t.lim
            || (p2 - p1).abs() > t.lim
            || (p1 - p0).abs() > t.lim
            || (q1 - q0).abs() > t.lim
            || (q2 - q1).abs() > t.lim
            || (q3 - q2).abs() > t.lim
            || (p0 - q0).abs() * 2 + (p1 - q1).abs() / 2 > t.mblim;
        if exceeds {
            return;
        }
        let flat_limit = 1 << self.shift;
        let flat = kind != Kind::Four
            && [p1, p2, p3].iter().all(|x| (x - p0).abs() <= flat_limit)
            && [q1, q2, q3].iter().all(|x| (x - q0).abs() <= flat_limit);
        let flat2 = flat
            && kind == Kind::Sixteen
            && (4..8).all(|i| (at(p - i) - p0).abs() <= flat_limit)
            && (4..8).all(|i| (at(q + i) - q0).abs() <= flat_limit);
        if flat2 {
            let mut out = v;
            for i in 1..15 {
                let window: i32 = (-7i32..=7)
                    .map(|tap| v[(i as i32 + tap).clamp(0, 15) as usize])
                    .sum();
                out[i] = (window + v[i] + 8) >> 4;
            }
            for (i, value) in out.iter().enumerate().take(15).skip(1) {
                buf[start + i * step] = *value as u16;
            }
        } else if flat {
            let r = |sum: i32| ((sum + 4) >> 3) as u16;
            buf[start + (p - 2) * step] = r(3 * p3 + 2 * p2 + p1 + p0 + q0);
            buf[start + (p - 1) * step] = r(2 * p3 + p2 + 2 * p1 + p0 + q0 + q1);
            buf[start + p * step] = r(p3 + p2 + p1 + 2 * p0 + q0 + q1 + q2);
            buf[start + q * step] = r(p2 + p1 + p0 + 2 * q0 + q1 + q2 + q3);
            buf[start + (q + 1) * step] = r(p1 + p0 + q0 + 2 * q1 + q2 + 2 * q3);
            buf[start + (q + 2) * step] = r(p0 + q0 + q1 + 2 * q2 + 3 * q3);
        } else {
            let offset = 0x80 << self.shift;
            let (ps1, ps0, qs0, qs1) = (p1 - offset, p0 - offset, q0 - offset, q1 - offset);
            let hev = (p1 - p0).abs() > t.hev || (q1 - q0).abs() > t.hev;
            let mut filter = if hev { self.clamp_signed(ps1 - qs1) } else { 0 };
            filter = self.clamp_signed(filter + 3 * (qs0 - ps0));
            let filter1 = self.clamp_signed(filter + 4) >> 3;
            let filter2 = self.clamp_signed(filter + 3) >> 3;
            buf[start + q * step] = (self.clamp_signed(qs0 - filter1) + offset) as u16;
            buf[start + p * step] = (self.clamp_signed(ps0 + filter2) + offset) as u16;
            let outer = if hev { 0 } else { (filter1 + 1) >> 1 };
            buf[start + (q + 1) * step] = (self.clamp_signed(qs1 - outer) + offset) as u16;
            buf[start + (p - 1) * step] = (self.clamp_signed(ps1 + outer) + offset) as u16;
        }
    }

    fn lines(
        &self,
        buf: &mut [u16],
        pos: usize,
        (step, along): (usize, usize),
        count: usize,
        kind: Kind,
        t: &Thresholds,
    ) {
        for i in 0..count {
            self.line(buf, pos + i * along, step, kind, t);
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn filter_vertical(
    f: &Filter,
    buf: &mut [u16],
    stride: usize,
    base: usize,
    masks: [u32; 4],
    table: &[Thresholds; 64],
    levels: &[u8],
) {
    let [mut m16, mut m8, mut m4, mut m4int] = masks;
    let mut mask = m16 | m8 | m4 | m4int;
    let mut pos = base;
    let mut column = 0;
    while mask != 0 {
        let t = &table[usize::from(levels[column])];
        if mask & 1 == 1 {
            let kind = if m16 & 1 == 1 {
                Some(Kind::Sixteen)
            } else if m8 & 1 == 1 {
                Some(Kind::Eight)
            } else if m4 & 1 == 1 {
                Some(Kind::Four)
            } else {
                None
            };
            if let Some(kind) = kind {
                f.lines(buf, pos, (1, stride), 8, kind, t);
            }
        }
        if m4int & 1 == 1 {
            f.lines(buf, pos + 4, (1, stride), 8, Kind::Four, t);
        }
        pos += 8;
        column += 1;
        m16 >>= 1;
        m8 >>= 1;
        m4 >>= 1;
        m4int >>= 1;
        mask >>= 1;
    }
}

#[allow(clippy::too_many_arguments)]
fn filter_horizontal(
    f: &Filter,
    buf: &mut [u16],
    stride: usize,
    base: usize,
    masks: [u32; 4],
    table: &[Thresholds; 64],
    levels: &[u8],
) {
    let [mut m16, mut m8, mut m4, mut m4int] = masks;
    let mut mask = m16 | m8 | m4 | m4int;
    let mut pos = base;
    let mut column = 0;
    let across = (stride, 1);
    while mask != 0 {
        let mut count = 1;
        if mask & 1 == 1 {
            let t = &table[usize::from(levels[column])];
            if m16 & 1 == 1 {
                if m16 & 3 == 3 {
                    f.lines(buf, pos, across, 16, Kind::Sixteen, t);
                    count = 2;
                } else {
                    f.lines(buf, pos, across, 8, Kind::Sixteen, t);
                }
            } else if m8 & 1 == 1 || m4 & 1 == 1 {
                let kind = if m8 & 1 == 1 { Kind::Eight } else { Kind::Four };
                f.lines(buf, pos, across, 8, kind, t);
                if m4int & 1 == 1 {
                    f.lines(buf, pos + 4 * stride, across, 8, Kind::Four, t);
                }
            } else {
                f.lines(buf, pos + 4 * stride, across, 8, Kind::Four, t);
            }
        }
        pos += 8 * count;
        column += count;
        m16 >>= count;
        m8 >>= count;
        m4 >>= count;
        m4int >>= count;
        mask >>= count;
    }
}

pub fn filter_frame(
    planes: [(&mut Vec<u16>, usize, usize); 3],
    mi: &[Mi],
    (mi_rows, mi_cols): (usize, usize),
    segment_levels: [u8; 8],
    sharpness: i32,
    bit_depth: u32,
) {
    let f = Filter {
        shift: bit_depth - 8,
    };
    let table = thresholds(sharpness, f.shift);
    let mut planes = planes;
    for mi_row in (0..mi_rows).step_by(SB_MI) {
        for mi_col in (0..mi_cols).step_by(SB_MI) {
            for (data, stride, ss) in planes.iter_mut() {
                let sb = Superblock {
                    mi,
                    mi_rows,
                    mi_cols,
                    mi_row,
                    mi_col,
                    ss: *ss,
                    segment_levels,
                };
                sb.filter_plane(&f, data, *stride, &table);
            }
        }
    }
}

struct Superblock<'a> {
    mi: &'a [Mi],
    mi_rows: usize,
    mi_cols: usize,
    mi_row: usize,
    mi_col: usize,
    ss: usize,
    segment_levels: [u8; 8],
}

impl Superblock<'_> {
    fn filter_plane(&self, f: &Filter, buf: &mut [u16], stride: usize, table: &[Thresholds; 64]) {
        let ss = self.ss;
        let step = 1usize << ss;
        let mut m16 = [0u32; SB_MI];
        let mut m8 = [0u32; SB_MI];
        let mut m4 = [0u32; SB_MI];
        let mut m4int = [0u32; SB_MI];
        let mut levels = [0u8; SB_MI * SB_MI];
        let origin = ((self.mi_row * 8) >> ss) * stride + ((self.mi_col * 8) >> ss);
        let rows = (0..SB_MI)
            .step_by(step)
            .take_while(|r| self.mi_row + r < self.mi_rows);

        for r in rows.clone() {
            let (mut m16c, mut m8c, mut m4c) = (0u32, 0u32, 0u32);
            for c in (0..SB_MI)
                .step_by(step)
                .take_while(|c| self.mi_col + c < self.mi_cols)
            {
                let m = &self.mi[(self.mi_row + r) * self.mi_cols + self.mi_col + c];
                let level = self.segment_levels[usize::from(m.segment)];
                levels[(r << 3) + (c >> ss)] = level;
                if level == 0 {
                    continue;
                }
                let tx = if ss == 0 {
                    m.tx
                } else if m.sb_type < BLOCK_8X8 {
                    0
                } else {
                    m.tx.min(UV_MAX_TX_420[usize::from(m.sb_type)])
                };
                let bit = 1u32 << (c >> ss);
                let border_c = ss == 1 && self.mi_col + c == self.mi_cols - 1;
                let border_r = ss == 1 && self.mi_row + r == self.mi_rows - 1;
                let (col_cell, row_cell) = (c >> ss, r >> ss);
                match tx {
                    2 | 3 => {
                        let mask = if tx == 3 { 3 } else { 1 };
                        if col_cell & mask == 0 {
                            if border_c { m8c |= bit } else { m16c |= bit }
                        }
                        if row_cell & mask == 0 {
                            if border_r {
                                m8[r] |= bit
                            } else {
                                m16[r] |= bit
                            }
                        }
                    }
                    _ => {
                        if tx == 1 || col_cell & 3 == 0 {
                            m8c |= bit
                        } else {
                            m4c |= bit
                        }
                        if tx == 1 || row_cell & 3 == 0 {
                            m8[r] |= bit
                        } else {
                            m4[r] |= bit
                        }
                        if tx == 0 && !border_c {
                            m4int[r] |= bit;
                        }
                    }
                }
            }
            let border = if self.mi_col == 0 { !1u32 } else { !0u32 };
            let base = origin + (r >> ss) * 8 * stride;
            filter_vertical(
                f,
                buf,
                stride,
                base,
                [m16c & border, m8c & border, m4c & border, m4int[r]],
                table,
                &levels[r << 3..],
            );
        }

        for r in rows {
            let border_r = ss == 1 && self.mi_row + r == self.mi_rows - 1;
            let inner = if border_r { 0 } else { m4int[r] };
            let masks = if self.mi_row + r == 0 {
                [0, 0, 0, inner]
            } else {
                [m16[r], m8[r], m4[r], inner]
            };
            let base = origin + (r >> ss) * 8 * stride;
            filter_horizontal(f, buf, stride, base, masks, table, &levels[r << 3..]);
        }
    }
}
