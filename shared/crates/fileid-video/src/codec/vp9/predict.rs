//! Intra prediction of one transform block from its already reconstructed neighbours.

#![allow(clippy::needless_range_loop)]

pub const DC_PRED: u8 = 0;
pub const V_PRED: u8 = 1;
pub const H_PRED: u8 = 2;
pub const D45_PRED: u8 = 3;
pub const D135_PRED: u8 = 4;
pub const D117_PRED: u8 = 5;
pub const D153_PRED: u8 = 6;
pub const D207_PRED: u8 = 7;
pub const D63_PRED: u8 = 8;
pub const TM_PRED: u8 = 9;

/// The pixels around a block: `above[0]` is the top-left corner and `above[1..=2 * size]` the row above it
/// (including the part above and to the right); `left[..size]` is the column to its left.
pub struct Edges {
    pub above: [u16; 65],
    pub left: [u16; 32],
    pub have_left: bool,
    pub have_above: bool,
}

fn avg2(a: u16, b: u16) -> u16 {
    ((u32::from(a) + u32::from(b) + 1) >> 1) as u16
}

fn avg3(a: u16, b: u16, c: u16) -> u16 {
    ((u32::from(a) + 2 * u32::from(b) + u32::from(c) + 2) >> 2) as u16
}

pub fn predict(
    mode: u8,
    size_log2: usize,
    edges: &Edges,
    dst: &mut [u16],
    stride: usize,
    bit_depth: u32,
) {
    let n = 4 << size_log2;
    let corner = edges.above[0];
    let a = |i: usize| edges.above[1 + i];
    let l = |i: usize| edges.left[i];
    let mut put = |r: usize, c: usize, v: u16| dst[r * stride + c] = v;
    match mode {
        V_PRED => (0..n).for_each(|r| (0..n).for_each(|c| put(r, c, a(c)))),
        H_PRED => (0..n).for_each(|r| (0..n).for_each(|c| put(r, c, l(r)))),
        TM_PRED => {
            let max = (1i32 << bit_depth) - 1;
            for r in 0..n {
                for c in 0..n {
                    let v = i32::from(l(r)) + i32::from(a(c)) - i32::from(corner);
                    put(r, c, v.clamp(0, max) as u16);
                }
            }
        }
        D45_PRED => {
            for r in 0..n {
                for c in 0..n {
                    let i = r + c;
                    let v = if i + 2 < 2 * n {
                        avg3(a(i), a(i + 1), a(i + 2))
                    } else {
                        a(2 * n - 1)
                    };
                    put(r, c, v);
                }
            }
        }
        D63_PRED => {
            for r in 0..n {
                for c in 0..n {
                    let i = r / 2 + c;
                    let v = if r & 1 == 1 {
                        avg3(a(i), a(i + 1), a(i + 2))
                    } else {
                        avg2(a(i), a(i + 1))
                    };
                    put(r, c, v);
                }
            }
        }
        D117_PRED => {
            let mut p = [[0u16; 32]; 32];
            for c in 0..n {
                p[0][c] = if c == 0 {
                    avg2(corner, a(0))
                } else {
                    avg2(a(c - 1), a(c))
                };
            }
            p[1][0] = avg3(l(0), corner, a(0));
            for c in 1..n {
                p[1][c] = if c == 1 {
                    avg3(corner, a(0), a(1))
                } else {
                    avg3(a(c - 2), a(c - 1), a(c))
                };
            }
            p[2][0] = avg3(corner, l(0), l(1));
            for r in 3..n {
                p[r][0] = avg3(l(r - 3), l(r - 2), l(r - 1));
            }
            for r in 2..n {
                for c in 1..n {
                    p[r][c] = p[r - 2][c - 1];
                }
            }
            copy_block(&p, n, dst, stride);
        }
        D135_PRED => {
            let mut p = [[0u16; 32]; 32];
            p[0][0] = avg3(l(0), corner, a(0));
            for c in 1..n {
                p[0][c] = if c == 1 {
                    avg3(corner, a(0), a(1))
                } else {
                    avg3(a(c - 2), a(c - 1), a(c))
                };
            }
            p[1][0] = avg3(corner, l(0), l(1));
            for r in 2..n {
                p[r][0] = avg3(l(r - 2), l(r - 1), l(r));
            }
            for r in 1..n {
                for c in 1..n {
                    p[r][c] = p[r - 1][c - 1];
                }
            }
            copy_block(&p, n, dst, stride);
        }
        D153_PRED => {
            let mut p = [[0u16; 32]; 32];
            p[0][0] = avg2(corner, l(0));
            for r in 1..n {
                p[r][0] = avg2(l(r - 1), l(r));
            }
            p[0][1] = avg3(l(0), corner, a(0));
            p[1][1] = avg3(corner, l(0), l(1));
            for r in 2..n {
                p[r][1] = avg3(l(r - 2), l(r - 1), l(r));
            }
            for c in 2..n {
                p[0][c] = if c == 2 {
                    avg3(corner, a(0), a(1))
                } else {
                    avg3(a(c - 3), a(c - 2), a(c - 1))
                };
            }
            for r in 1..n {
                for c in 2..n {
                    p[r][c] = p[r - 1][c - 2];
                }
            }
            copy_block(&p, n, dst, stride);
        }
        D207_PRED => {
            let mut p = [[0u16; 32]; 32];
            for r in 0..n - 1 {
                p[r][0] = avg2(l(r), l(r + 1));
            }
            p[n - 1][0] = l(n - 1);
            for r in 0..n - 2 {
                p[r][1] = avg3(l(r), l(r + 1), l(r + 2));
            }
            p[n - 2][1] = avg3(l(n - 2), l(n - 1), l(n - 1));
            p[n - 1][1] = l(n - 1);
            for c in 2..n {
                p[n - 1][c] = l(n - 1);
            }
            for r in (0..n - 1).rev() {
                for c in 2..n {
                    p[r][c] = p[r + 1][c - 2];
                }
            }
            copy_block(&p, n, dst, stride);
        }
        _ => dc(n, edges, dst, stride, bit_depth),
    }
}

fn copy_block(p: &[[u16; 32]; 32], n: usize, dst: &mut [u16], stride: usize) {
    for (r, row) in p.iter().take(n).enumerate() {
        dst[r * stride..r * stride + n].copy_from_slice(&row[..n]);
    }
}

fn dc(n: usize, edges: &Edges, dst: &mut [u16], stride: usize, bit_depth: u32) {
    let above: u32 = edges.above[1..=n].iter().map(|v| u32::from(*v)).sum();
    let left: u32 = edges.left[..n].iter().map(|v| u32::from(*v)).sum();
    let n32 = n as u32;
    let value = match (edges.have_left, edges.have_above) {
        (true, true) => (above + left + n32) / (2 * n32),
        (true, false) => (left + n32 / 2) / n32,
        (false, true) => (above + n32 / 2) / n32,
        (false, false) => 128 << (bit_depth - 8),
    } as u16;
    for r in 0..n {
        dst[r * stride..r * stride + n].fill(value);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn edges() -> Edges {
        let mut above = [0u16; 65];
        for (i, v) in above.iter_mut().enumerate() {
            *v = (i * 3) as u16;
        }
        let mut left = [0u16; 32];
        for (i, v) in left.iter_mut().enumerate() {
            *v = 200 - i as u16;
        }
        Edges {
            above,
            left,
            have_left: true,
            have_above: true,
        }
    }

    #[test]
    fn vertical_and_horizontal_copy_their_edge() {
        let e = edges();
        let mut block = [0u16; 16];
        predict(V_PRED, 0, &e, &mut block, 4, 8);
        assert_eq!(block[..4], [3, 6, 9, 12]);
        predict(H_PRED, 0, &e, &mut block, 4, 8);
        assert_eq!(block[..4], [200; 4]);
        assert_eq!(block[12..], [197; 4]);
    }

    #[test]
    fn dc_without_neighbours_is_mid_grey_at_every_depth() {
        let mut e = edges();
        e.have_left = false;
        e.have_above = false;
        let mut block = [0u16; 16];
        predict(DC_PRED, 0, &e, &mut block, 4, 8);
        assert_eq!(block, [128; 16]);
        predict(DC_PRED, 0, &e, &mut block, 4, 10);
        assert_eq!(block, [512; 16]);
    }

    #[test]
    fn every_mode_fills_every_pixel_of_the_largest_block() {
        let e = edges();
        for mode in 0..=TM_PRED {
            let mut block = vec![0xffffu16; 32 * 32];
            predict(mode, 3, &e, &mut block, 32, 8);
            assert!(block.iter().all(|p| *p < 256), "mode {mode}");
        }
    }
}
