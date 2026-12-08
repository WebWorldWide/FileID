//! Loop filters (RFC 6386 section 15), applied to the whole reconstructed frame.

use super::predict::Buf;

#[derive(Clone, Copy, Default)]
pub struct MbFilter {
    pub level: u8,
    pub inner_edges: bool,
}

fn s8(v: i32) -> i32 {
    v.clamp(-128, 127)
}

fn to_signed(v: u8) -> i32 {
    i32::from(v) - 128
}

fn to_pixel(v: i32) -> u8 {
    (s8(v) + 128) as u8
}

struct Segment<'a> {
    d: &'a mut [u8],
    q0: usize,
    step: usize,
}

impl Segment<'_> {
    fn px(&self, k: isize) -> u8 {
        self.d[(self.q0 as isize + k * self.step as isize) as usize]
    }

    fn set(&mut self, k: isize, v: u8) {
        let i = (self.q0 as isize + k * self.step as isize) as usize;
        self.d[i] = v;
    }

    fn edge_ok(&self, limit: i32) -> bool {
        let diff = |a: isize, b: isize| (i32::from(self.px(a)) - i32::from(self.px(b))).abs();
        diff(-1, 0) * 2 + diff(-2, 1) / 2 <= limit
    }

    fn interior_ok(&self, interior: i32) -> bool {
        let diff = |a: isize, b: isize| (i32::from(self.px(a)) - i32::from(self.px(b))).abs();
        [(-4, -3), (-3, -2), (-2, -1), (3, 2), (2, 1), (1, 0)]
            .into_iter()
            .all(|(a, b)| diff(a, b) <= interior)
    }

    fn high_variance(&self, threshold: i32) -> bool {
        let diff = |a: isize, b: isize| (i32::from(self.px(a)) - i32::from(self.px(b))).abs();
        diff(-2, -1) > threshold || diff(1, 0) > threshold
    }

    fn common_adjust(&mut self, use_outer_taps: bool) -> i32 {
        let (p1, p0) = (to_signed(self.px(-2)), to_signed(self.px(-1)));
        let (q0, q1) = (to_signed(self.px(0)), to_signed(self.px(1)));
        let outer = if use_outer_taps { s8(p1 - q1) } else { 0 };
        let a = s8(outer + 3 * (q0 - p0));
        let b = s8(a + 3) >> 3;
        let a = s8(a + 4) >> 3;
        self.set(0, to_pixel(q0 - a));
        self.set(-1, to_pixel(p0 + b));
        a
    }

    fn simple(&mut self, edge_limit: i32) {
        if self.edge_ok(edge_limit) {
            self.common_adjust(true);
        }
    }

    fn subblock(&mut self, hev: i32, interior: i32, edge_limit: i32) {
        if !(self.edge_ok(edge_limit) && self.interior_ok(interior)) {
            return;
        }
        let (p1, q1) = (to_signed(self.px(-2)), to_signed(self.px(1)));
        let high = self.high_variance(hev);
        let a = (self.common_adjust(high) + 1) >> 1;
        if !high {
            self.set(1, to_pixel(q1 - a));
            self.set(-2, to_pixel(p1 + a));
        }
    }

    fn macroblock(&mut self, hev: i32, interior: i32, edge_limit: i32) {
        if !(self.edge_ok(edge_limit) && self.interior_ok(interior)) {
            return;
        }
        if self.high_variance(hev) {
            self.common_adjust(true);
            return;
        }
        let p = [-1isize, -2, -3].map(|k| to_signed(self.px(k)));
        let q = [0isize, 1, 2].map(|k| to_signed(self.px(k)));
        let w = s8(s8(p[1] - q[1]) + 3 * (q[0] - p[0]));
        for (i, weight) in [27, 18, 9].into_iter().enumerate() {
            let a = s8((weight * w + 63) >> 7);
            self.set(i as isize, to_pixel(q[i] - a));
            self.set(-1 - i as isize, to_pixel(p[i] + a));
        }
    }
}

#[derive(Clone, Copy)]
enum Kind {
    Simple,
    Macroblock,
    Subblock,
}

#[derive(Clone, Copy)]
struct Limits {
    mb_edge: i32,
    sub_edge: i32,
    interior: i32,
    hev: i32,
}

fn limits(level: u8, sharpness: u8, key_frame: bool) -> Limits {
    let level = i32::from(level);
    let mut interior = level;
    if sharpness > 0 {
        interior >>= if sharpness > 4 { 2 } else { 1 };
        interior = interior.min(9 - i32::from(sharpness));
    }
    let interior = interior.max(1);
    let hev = match (key_frame, level) {
        (true, 40..) => 2,
        (true, 15..=39) => 1,
        (false, 40..) => 3,
        (false, 20..=39) => 2,
        (false, 15..=19) => 1,
        _ => 0,
    };
    Limits {
        mb_edge: (level + 2) * 2 + interior,
        sub_edge: level * 2 + interior,
        interior,
        hev,
    }
}

fn filter_edge(
    buf: &mut Buf,
    x: usize,
    y: usize,
    len: usize,
    vertical: bool,
    kind: Kind,
    l: &Limits,
) {
    let q0 = buf.at(x, y);
    let (across, along) = if vertical {
        (1, buf.stride)
    } else {
        (buf.stride, 1)
    };
    for i in 0..len {
        let mut seg = Segment {
            d: &mut buf.data,
            q0: q0 + i * along,
            step: across,
        };
        match kind {
            Kind::Simple => seg.simple(l.sub_edge),
            Kind::Macroblock => seg.macroblock(l.hev, l.interior, l.mb_edge),
            Kind::Subblock => seg.subblock(l.hev, l.interior, l.sub_edge),
        }
    }
}

pub fn filter_frame(
    planes: &mut [Buf; 3],
    mb_cols: usize,
    mb_rows: usize,
    info: &[MbFilter],
    simple: bool,
    sharpness: u8,
    key_frame: bool,
) {
    for mby in 0..mb_rows {
        for mbx in 0..mb_cols {
            let mb = info[mby * mb_cols + mbx];
            if mb.level == 0 {
                continue;
            }
            let l = limits(mb.level, sharpness, key_frame);
            let count = if simple { 1 } else { 3 };
            for vertical in [true, false] {
                let on_frame_edge = if vertical { mbx == 0 } else { mby == 0 };
                for (p, buf) in planes.iter_mut().enumerate().take(count) {
                    let n = if p == 0 { 16 } else { 8 };
                    let (x, y) = (mbx * n, mby * n);
                    if !on_frame_edge {
                        let kind = if simple {
                            Kind::Simple
                        } else {
                            Kind::Macroblock
                        };
                        let mut lim = l;
                        if simple {
                            lim.sub_edge = l.mb_edge;
                        }
                        filter_edge(buf, x, y, n, vertical, kind, &lim);
                    }
                    if mb.inner_edges {
                        for k in (4..n).step_by(4) {
                            let (ex, ey) = if vertical { (x + k, y) } else { (x, y + k) };
                            let kind = if simple { Kind::Simple } else { Kind::Subblock };
                            filter_edge(buf, ex, ey, n, vertical, kind, &l);
                        }
                    }
                }
            }
        }
    }
}
