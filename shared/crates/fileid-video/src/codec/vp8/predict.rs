//! Intra prediction (RFC 6386 section 12) over a bordered frame buffer.

use super::tables::{
    B_DC_PRED, B_HD_PRED, B_HE_PRED, B_HU_PRED, B_LD_PRED, B_RD_PRED, B_TM_PRED, B_VE_PRED,
    B_VL_PRED, B_VR_PRED, DC_PRED, H_PRED, TM_PRED, V_PRED,
};

const ABOVE_BORDER: u8 = 127;
const LEFT_BORDER: u8 = 129;
const RIGHT_PAD: usize = 4;

/// One plane with a one-pixel border above and to the left, filled with the values the
/// specification assumes for pixels outside the frame, plus four spare columns on the right.
pub struct Buf {
    pub stride: usize,
    pub data: Vec<u8>,
}

impl Buf {
    pub fn new(width: usize, height: usize) -> Self {
        let stride = width + 1 + RIGHT_PAD;
        let mut data = vec![0u8; stride * (height + 1)];
        data[..stride].fill(ABOVE_BORDER);
        for row in 1..=height {
            data[row * stride] = LEFT_BORDER;
        }
        Self { stride, data }
    }

    pub fn at(&self, x: usize, y: usize) -> usize {
        (y + 1) * self.stride + x + 1
    }

    pub fn above(&self, x: usize, y: usize, len: usize) -> &[u8] {
        let i = self.at(x, y) - self.stride;
        &self.data[i..i + len]
    }

    pub fn row(&self, x: usize, y: usize, len: usize) -> &[u8] {
        let i = self.at(x, y);
        &self.data[i..i + len]
    }
}

fn clamp255(v: i32) -> u8 {
    v.clamp(0, 255) as u8
}

pub fn predict_block(buf: &mut Buf, x: usize, y: usize, n: usize, mode: u8, edges: (bool, bool)) {
    let (have_above, have_left) = edges;
    let base = buf.at(x, y);
    let stride = buf.stride;
    let above: Vec<i32> = (0..n)
        .map(|i| i32::from(buf.data[base - stride + i]))
        .collect();
    let left: Vec<i32> = (0..n)
        .map(|j| i32::from(buf.data[base + j * stride - 1]))
        .collect();
    let corner = i32::from(buf.data[base - stride - 1]);
    let shift = n.trailing_zeros();
    let sum_above: i32 = above.iter().sum();
    let sum_left: i32 = left.iter().sum();
    let half = n as i32 / 2;
    for (r, &l) in left.iter().enumerate() {
        for (c, &a) in above.iter().enumerate() {
            buf.data[base + r * stride + c] = match mode {
                DC_PRED => match (have_above, have_left) {
                    (true, true) => ((sum_above + sum_left + n as i32) >> (shift + 1)) as u8,
                    (true, false) => ((sum_above + half) >> shift) as u8,
                    (false, true) => ((sum_left + half) >> shift) as u8,
                    (false, false) => 128,
                },
                V_PRED => a as u8,
                H_PRED => l as u8,
                TM_PRED => clamp255(l + a - corner),
                _ => 128,
            };
        }
    }
}

fn avg2(a: u8, b: u8) -> u8 {
    ((u16::from(a) + u16::from(b) + 1) >> 1) as u8
}

fn avg3(a: u8, b: u8, c: u8) -> u8 {
    ((u16::from(a) + 2 * u16::from(b) + u16::from(c) + 2) >> 2) as u8
}

/// `e` holds L[3], L[2], L[1], L[0], P, A[0..8] so that E[i] = e[i], A[i] = e[5 + i] and L[i] = e[3 - i].
pub fn predict_subblock(e: &[u8; 13], mode: u8) -> [[u8; 4]; 4] {
    let a = |i: usize| e[5 + i];
    let l = |i: usize| e[3 - i];
    let p = e[4];
    let avg3e = |i: usize| avg3(e[i - 1], e[i], e[i + 1]);
    let avg2e = |i: usize| avg2(e[i], e[i + 1]);
    let avg3a = |j: usize| avg3(e[4 + j], e[5 + j], e[6 + j]);
    let mut b = [[0u8; 4]; 4];
    match mode {
        B_DC_PRED => {
            let sum: u32 = (0..4).map(|i| u32::from(a(i)) + u32::from(l(i))).sum();
            b = [[((sum + 4) >> 3) as u8; 4]; 4];
        }
        B_TM_PRED => {
            for (r, row) in b.iter_mut().enumerate() {
                for (c, v) in row.iter_mut().enumerate() {
                    *v = clamp255(i32::from(l(r)) + i32::from(a(c)) - i32::from(p));
                }
            }
        }
        B_VE_PRED => {
            for c in 0..4 {
                let v = avg3a(c);
                for row in &mut b {
                    row[c] = v;
                }
            }
        }
        B_HE_PRED => {
            let rows = [
                avg3(p, l(0), l(1)),
                avg3(l(0), l(1), l(2)),
                avg3(l(1), l(2), l(3)),
                avg3(l(2), l(3), l(3)),
            ];
            for (row, v) in b.iter_mut().zip(rows) {
                *row = [v; 4];
            }
        }
        B_LD_PRED => {
            b[0][0] = avg3a(1);
            b[0][1] = avg3a(2);
            b[1][0] = b[0][1];
            b[0][2] = avg3a(3);
            b[1][1] = b[0][2];
            b[2][0] = b[0][2];
            b[0][3] = avg3a(4);
            b[1][2] = b[0][3];
            b[2][1] = b[0][3];
            b[3][0] = b[0][3];
            b[1][3] = avg3a(5);
            b[2][2] = b[1][3];
            b[3][1] = b[1][3];
            b[2][3] = avg3a(6);
            b[3][2] = b[2][3];
            b[3][3] = avg3(a(6), a(7), a(7));
        }
        B_RD_PRED => {
            b[3][0] = avg3e(1);
            b[3][1] = avg3e(2);
            b[2][0] = b[3][1];
            b[3][2] = avg3e(3);
            b[2][1] = b[3][2];
            b[1][0] = b[3][2];
            b[3][3] = avg3e(4);
            b[2][2] = b[3][3];
            b[1][1] = b[3][3];
            b[0][0] = b[3][3];
            b[2][3] = avg3e(5);
            b[1][2] = b[2][3];
            b[0][1] = b[2][3];
            b[1][3] = avg3e(6);
            b[0][2] = b[1][3];
            b[0][3] = avg3e(7);
        }
        B_VR_PRED => {
            b[3][0] = avg3e(2);
            b[2][0] = avg3e(3);
            b[3][1] = avg3e(4);
            b[1][0] = b[3][1];
            b[2][1] = avg2e(4);
            b[0][0] = b[2][1];
            b[3][2] = avg3e(5);
            b[1][1] = b[3][2];
            b[2][2] = avg2e(5);
            b[0][1] = b[2][2];
            b[3][3] = avg3e(6);
            b[1][2] = b[3][3];
            b[2][3] = avg2e(6);
            b[0][2] = b[2][3];
            b[1][3] = avg3e(7);
            b[0][3] = avg2e(7);
        }
        B_VL_PRED => {
            let avg2a = |j: usize| avg2(a(j), a(j + 1));
            b[0][0] = avg2a(0);
            b[1][0] = avg3a(1);
            b[2][0] = avg2a(1);
            b[0][1] = b[2][0];
            b[1][1] = avg3a(2);
            b[3][0] = b[1][1];
            b[2][1] = avg2a(2);
            b[0][2] = b[2][1];
            b[3][1] = avg3a(3);
            b[1][2] = b[3][1];
            b[2][2] = avg2a(3);
            b[0][3] = b[2][2];
            b[3][2] = avg3a(4);
            b[1][3] = b[3][2];
            b[2][3] = avg3a(5);
            b[3][3] = avg3a(6);
        }
        B_HD_PRED => {
            b[3][0] = avg2e(0);
            b[3][1] = avg3e(1);
            b[2][0] = avg2e(1);
            b[3][2] = b[2][0];
            b[2][1] = avg3e(2);
            b[3][3] = b[2][1];
            b[2][2] = avg2e(2);
            b[1][0] = b[2][2];
            b[2][3] = avg3e(3);
            b[1][1] = b[2][3];
            b[1][2] = avg2e(3);
            b[0][0] = b[1][2];
            b[1][3] = avg3e(4);
            b[0][1] = b[1][3];
            b[0][2] = avg3e(5);
            b[0][3] = avg3e(6);
        }
        B_HU_PRED => {
            let avg2l = |i: usize| avg2(l(i), l(i + 1));
            let avg3l = |i: usize| avg3(l(i - 1), l(i), l(i + 1));
            b[0][0] = avg2l(0);
            b[0][1] = avg3l(1);
            b[0][2] = avg2l(1);
            b[1][0] = b[0][2];
            b[0][3] = avg3l(2);
            b[1][1] = b[0][3];
            b[1][2] = avg2l(2);
            b[2][0] = b[1][2];
            b[1][3] = avg3(l(2), l(3), l(3));
            b[2][1] = b[1][3];
            let last = l(3);
            b[2][2] = last;
            b[2][3] = last;
            b[3] = [last; 4];
        }
        _ => b = [[128; 4]; 4],
    }
    b
}

#[cfg(test)]
mod tests {
    use super::*;

    fn edge(l: [u8; 4], p: u8, a: [u8; 8]) -> [u8; 13] {
        let mut e = [0u8; 13];
        for i in 0..4 {
            e[3 - i] = l[i];
        }
        e[4] = p;
        e[5..].copy_from_slice(&a);
        e
    }

    #[test]
    fn border_values_follow_the_specification() {
        let buf = Buf::new(16, 16);
        assert!(buf.row(0, 0, 16).len() == 16);
        assert_eq!(buf.data[buf.at(0, 0) - buf.stride], 127);
        assert_eq!(buf.data[buf.at(0, 0) - buf.stride - 1], 127);
        assert_eq!(buf.data[buf.at(0, 5) - 1], 129);
    }

    #[test]
    fn dc_without_neighbours_is_128_and_tm_on_flat_edges_is_flat() {
        let mut buf = Buf::new(16, 16);
        predict_block(&mut buf, 0, 0, 16, DC_PRED, (false, false));
        assert!(buf.row(0, 7, 16).iter().all(|v| *v == 128));
        predict_block(&mut buf, 0, 0, 16, TM_PRED, (false, false));
        assert!(buf.row(0, 3, 16).iter().all(|v| *v == 129));
    }

    #[test]
    fn subblock_dc_and_diagonals_on_a_flat_edge_stay_flat() {
        let e = edge([90; 4], 90, [90; 8]);
        for mode in [
            B_DC_PRED, B_TM_PRED, B_VE_PRED, B_HE_PRED, B_LD_PRED, B_RD_PRED, B_VR_PRED, B_VL_PRED,
            B_HD_PRED, B_HU_PRED,
        ] {
            assert!(
                predict_subblock(&e, mode)
                    .iter()
                    .flatten()
                    .all(|v| *v == 90)
            );
        }
    }

    #[test]
    fn horizontal_and_vertical_subblock_modes_smooth_with_the_corner() {
        let e = edge([10, 20, 30, 40], 0, [4, 8, 12, 16, 20, 24, 28, 32]);
        let ve = predict_subblock(&e, B_VE_PRED);
        assert_eq!(ve[0][0], avg3(0, 4, 8));
        assert_eq!(ve[3][3], avg3(12, 16, 20));
        let he = predict_subblock(&e, B_HE_PRED);
        assert_eq!(he[0][0], avg3(0, 10, 20));
        assert_eq!(he[3][2], avg3(30, 40, 40));
    }
}
