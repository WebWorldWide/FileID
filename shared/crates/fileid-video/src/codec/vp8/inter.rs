//! Motion compensation (RFC 6386 section 18): six-tap and bilinear sub-pixel prediction from a
//! reference plane that extends infinitely by repeating its edge pixels.

use super::inter_tables::SIX_TAP;
use super::predict::Buf;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Filter {
    SixTap,
    Bilinear,
}

pub struct Reference<'a> {
    pub buf: &'a Buf,
    pub width: usize,
    pub height: usize,
}

const MAX_BLOCK: usize = 16;
const WINDOW: usize = MAX_BLOCK + 5;

fn fetch(r: &Reference<'_>, left: i32, top: i32, cols: usize, rows: usize, out: &mut [u8]) {
    let (max_x, max_y) = (r.width as i32 - 1, r.height as i32 - 1);
    for row in 0..rows {
        let sy = (top + row as i32).clamp(0, max_y) as usize;
        for col in 0..cols {
            let sx = (left + col as i32).clamp(0, max_x) as usize;
            out[row * cols + col] = r.buf.data[r.buf.at(sx, sy)];
        }
    }
}

fn round_clamp(sum: i32) -> u8 {
    ((sum + 64) >> 7).clamp(0, 255) as u8
}

/// Predicts the `w` by `h` block at (`x`, `y`) of `dst` from `reference` displaced by a vector given
/// in 1/8 pixels of this plane.
#[allow(clippy::too_many_arguments)]
pub fn predict(
    reference: &Reference<'_>,
    dst: &mut Buf,
    x: usize,
    y: usize,
    w: usize,
    h: usize,
    mv_row: i32,
    mv_col: i32,
    filter: Filter,
) {
    let left = x as i32 + (mv_col >> 3);
    let top = y as i32 + (mv_row >> 3);
    let (fx, fy) = ((mv_col & 7) as usize, (mv_row & 7) as usize);
    let mut block = [0u8; MAX_BLOCK * MAX_BLOCK];
    if fx == 0 && fy == 0 {
        fetch(reference, left, top, w, h, &mut block);
    } else {
        let mut window = [0u8; WINDOW * WINDOW];
        let mut pass = [0u8; WINDOW * MAX_BLOCK];
        match filter {
            Filter::SixTap => {
                let (cols, rows) = (w + 5, h + 5);
                fetch(reference, left - 2, top - 2, cols, rows, &mut window);
                let hf = &SIX_TAP[fx];
                for r in 0..rows {
                    for c in 0..w {
                        let sum: i32 = (0..6)
                            .map(|k| hf[k] * i32::from(window[r * cols + c + k]))
                            .sum();
                        pass[r * w + c] = round_clamp(sum);
                    }
                }
                let vf = &SIX_TAP[fy];
                for r in 0..h {
                    for c in 0..w {
                        let sum: i32 = (0..6)
                            .map(|k| vf[k] * i32::from(pass[(r + k) * w + c]))
                            .sum();
                        block[r * w + c] = round_clamp(sum);
                    }
                }
            }
            Filter::Bilinear => {
                let (cols, rows) = (w + 1, h + 1);
                fetch(reference, left, top, cols, rows, &mut window);
                let (ha, hb) = (128 - 16 * fx as i32, 16 * fx as i32);
                for r in 0..rows {
                    for c in 0..w {
                        let sum = ha * i32::from(window[r * cols + c])
                            + hb * i32::from(window[r * cols + c + 1]);
                        pass[r * w + c] = round_clamp(sum);
                    }
                }
                let (va, vb) = (128 - 16 * fy as i32, 16 * fy as i32);
                for r in 0..h {
                    for c in 0..w {
                        let sum =
                            va * i32::from(pass[r * w + c]) + vb * i32::from(pass[(r + 1) * w + c]);
                        block[r * w + c] = round_clamp(sum);
                    }
                }
            }
        }
    }
    for r in 0..h {
        let at = dst.at(x, y + r);
        dst.data[at..at + w].copy_from_slice(&block[r * w..(r + 1) * w]);
    }
}
