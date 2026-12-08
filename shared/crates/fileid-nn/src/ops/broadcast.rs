//! Numpy-style broadcasting: the output shape, and a walk over it that hands contiguous inner runs
//! to a kernel so the common cases (same shape, scalar, trailing or per-channel operand) run as
//! plain vector loops.

use crate::error::{Result, bail};
use crate::pool;

pub fn shape(a: &[usize], b: &[usize]) -> Result<Vec<usize>> {
    let rank = a.len().max(b.len());
    let mut out = vec![0; rank];
    for i in 0..rank {
        let da = if i + a.len() >= rank { a[i + a.len() - rank] } else { 1 };
        let db = if i + b.len() >= rank { b[i + b.len() - rank] } else { 1 };
        out[i] = match (da, db) {
            (x, y) if x == y => x,
            (1, y) => y,
            (x, 1) => x,
            _ => bail!("shapes {a:?} and {b:?} do not broadcast"),
        };
    }
    Ok(out)
}

pub fn shape_n(shapes: &[&[usize]]) -> Result<Vec<usize>> {
    let mut out: Vec<usize> = Vec::new();
    for s in shapes {
        out = shape(&out, s)?;
    }
    Ok(out)
}

/// Strides of `shape` laid against `out` (right-aligned), 0 along broadcast axes.
fn strides(shape: &[usize], out: &[usize]) -> Vec<usize> {
    let rank = out.len();
    let mut strides = vec![0; rank];
    let mut stride = 1;
    for i in (0..shape.len()).rev() {
        let axis = rank - shape.len() + i;
        strides[axis] = if shape[i] == 1 { 0 } else { stride };
        stride *= shape[i];
    }
    strides
}

/// A walk over `out` for `n` operands: dims that are contiguous for every operand are merged, so
/// the innermost run is as long as possible.
pub struct Walk {
    pub dims: Vec<usize>,
    pub strides: Vec<Vec<usize>>,
}

impl Walk {
    pub fn new(out: &[usize], operands: &[&[usize]]) -> Self {
        let all: Vec<Vec<usize>> = operands.iter().map(|s| strides(s, out)).collect();
        let mut dims: Vec<usize> = Vec::new();
        let mut merged: Vec<Vec<usize>> = vec![Vec::new(); operands.len()];
        for axis in 0..out.len() {
            let d = out[axis];
            if d == 1 {
                continue;
            }
            let can_merge = !dims.is_empty()
                && all.iter().zip(&merged).all(|(s, m)| {
                    let prev = *m.last().unwrap();
                    prev == s[axis] * d
                });
            if can_merge {
                *dims.last_mut().unwrap() *= d;
                for (s, m) in all.iter().zip(merged.iter_mut()) {
                    *m.last_mut().unwrap() = s[axis];
                }
            } else {
                dims.push(d);
                for (s, m) in all.iter().zip(merged.iter_mut()) {
                    m.push(s[axis]);
                }
            }
        }
        if dims.is_empty() {
            dims.push(1);
            for m in &mut merged {
                m.push(0);
            }
        }
        Self { dims, strides: merged }
    }

    pub fn inner(&self) -> usize {
        *self.dims.last().unwrap()
    }

    pub fn inner_strides(&self) -> Vec<usize> {
        self.strides.iter().map(|s| *s.last().unwrap()).collect()
    }

    /// Operand offsets at the start of outer run `index`.
    pub fn offsets(&self, index: usize) -> Vec<usize> {
        let rank = self.dims.len() - 1;
        let mut offsets = vec![0; self.strides.len()];
        let mut rest = index;
        for axis in (0..rank).rev() {
            let i = rest % self.dims[axis];
            rest /= self.dims[axis];
            for (o, s) in offsets.iter_mut().zip(&self.strides) {
                *o += i * s[axis];
            }
        }
        offsets
    }
}

/// Element-wise `out = f(a, b)` with broadcasting, split across the pool for large outputs.
pub fn binary<A: Copy + Sync, B: Copy + Sync, O: Copy + Send>(
    a: &[A],
    a_shape: &[usize],
    b: &[B],
    b_shape: &[usize],
    out: &mut [O],
    out_shape: &[usize],
    f: impl Fn(A, B) -> O + Sync,
) {
    let walk = Walk::new(out_shape, &[a_shape, b_shape]);
    let inner = walk.inner();
    let s = walk.inner_strides();
    let (sa, sb) = (s[0], s[1]);
    let run = |index: usize, dst: &mut [O]| {
        let o = walk.offsets(index);
        let (ao, bo) = (o[0], o[1]);
        match (sa, sb) {
            (1, 1) => {
                for ((d, x), y) in dst.iter_mut().zip(&a[ao..ao + inner]).zip(&b[bo..bo + inner]) {
                    *d = f(*x, *y);
                }
            }
            (1, 0) => {
                let y = b[bo];
                for (d, x) in dst.iter_mut().zip(&a[ao..ao + inner]) {
                    *d = f(*x, y);
                }
            }
            (0, 1) => {
                let x = a[ao];
                for (d, y) in dst.iter_mut().zip(&b[bo..bo + inner]) {
                    *d = f(x, *y);
                }
            }
            _ => {
                for (i, d) in dst.iter_mut().enumerate() {
                    *d = f(a[ao + i * sa], b[bo + i * sb]);
                }
            }
        }
    };
    for_each_run(out, inner, &run);
}

/// Element-wise `out = f(c, a, b)` with broadcasting over three operands.
pub fn ternary<C: Copy + Sync, A: Copy + Sync, B: Copy + Sync, O: Copy + Send>(
    (c, c_shape): (&[C], &[usize]),
    (a, a_shape): (&[A], &[usize]),
    (b, b_shape): (&[B], &[usize]),
    out: &mut [O],
    out_shape: &[usize],
    f: impl Fn(C, A, B) -> O + Sync,
) {
    let walk = Walk::new(out_shape, &[c_shape, a_shape, b_shape]);
    let inner = walk.inner();
    let s = walk.inner_strides();
    let run = |index: usize, dst: &mut [O]| {
        let o = walk.offsets(index);
        for (i, d) in dst.iter_mut().enumerate() {
            *d = f(c[o[0] + i * s[0]], a[o[1] + i * s[1]], b[o[2] + i * s[2]]);
        }
    };
    for_each_run(out, inner, &run);
}

/// Runs `f(run_index, run)` over consecutive runs of `inner` elements of `out`.
pub fn for_each_run<O: Send>(out: &mut [O], inner: usize, f: &(dyn Fn(usize, &mut [O]) + Sync)) {
    let runs = out.len().checked_div(inner).unwrap_or(0);
    if out.len() < 1 << 15 || runs == 0 {
        for (index, dst) in out.chunks_mut(inner.max(1)).enumerate() {
            f(index, dst);
        }
        return;
    }
    let per_chunk = pool::chunk_len(runs, (1 << 14) / inner + 1);
    pool::for_each_chunk_mut(out, per_chunk * inner, &|chunk, piece| {
        for (j, dst) in piece.chunks_mut(inner).enumerate() {
            f(chunk * per_chunk + j, dst);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shapes_broadcast_like_numpy() {
        assert_eq!(shape(&[2, 1, 4], &[3, 1]).unwrap(), [2, 3, 4]);
        assert_eq!(shape(&[], &[5]).unwrap(), [5]);
        assert!(shape(&[2], &[3]).is_err());
    }

    #[test]
    fn broadcast_arithmetic_covers_every_stride_pattern() {
        let a: Vec<f32> = (0..24).map(|v| v as f32).collect();
        let b = [100.0f32, 200.0, 300.0];
        let mut out = vec![0f32; 24];
        binary(&a, &[2, 3, 4], &b, &[3, 1], &mut out, &[2, 3, 4], |x, y| x + y);
        assert_eq!(out[5], 5.0 + 200.0);
        assert_eq!(out[23], 23.0 + 300.0);
        let c = [1.0f32, 2.0, 3.0, 4.0];
        binary(&c, &[4], &a, &[2, 3, 4], &mut out, &[2, 3, 4], |x, y| y - x);
        assert_eq!(out[7], 7.0 - 4.0);
        let col = [1.0f32, 2.0];
        let row = [10.0f32, 20.0, 30.0];
        let mut grid = vec![0f32; 6];
        binary(&col, &[2, 1], &row, &[1, 3], &mut grid, &[2, 3], |x, y| x * y);
        assert_eq!(grid, [10.0, 20.0, 30.0, 20.0, 40.0, 60.0]);
    }
}
