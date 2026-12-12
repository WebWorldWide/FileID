//! Operators that move data without arithmetic: transpose, concat, slice, gather, pad, expand,
//! and the shape bookkeeping of reshape and friends.

use super::broadcast::{Walk, for_each_run};
use super::{Ctx, Known};
use crate::error::{Result, bail, ensure};
use crate::tensor::{Data, Tensor, numel};

/// A possibly negative axis resolved against `rank`.
pub fn axis(axis: i64, rank: usize) -> Result<usize> {
    let r = rank as i64;
    let a = if axis < 0 { axis + r } else { axis };
    ensure!(
        (0..r.max(1)).contains(&a),
        "axis {axis} is out of range for rank {rank}"
    );
    Ok(a as usize)
}

pub fn perm(perm: Option<&[usize]>, rank: usize) -> Result<Vec<usize>> {
    let perm = perm.map_or_else(|| (0..rank).rev().collect(), <[usize]>::to_vec);
    ensure!(perm.len() == rank, "permutation {perm:?} does not fit rank {rank}");
    let mut seen = vec![false; rank];
    for &p in &perm {
        ensure!(p < rank && !seen[p], "invalid permutation {perm:?}");
        seen[p] = true;
    }
    Ok(perm)
}

pub fn shape_values(values: &[i64]) -> Result<Vec<usize>> {
    values
        .iter()
        .map(|v| usize::try_from(*v).map_err(|_| crate::Error::new(format!("negative dimension {v}"))))
        .collect()
}

pub fn shape_range(rank: usize, start: i64, end: Option<i64>) -> (usize, usize) {
    let r = rank as i64;
    let clamp = |v: i64| (if v < 0 { v + r } else { v }).clamp(0, r) as usize;
    let (a, b) = (clamp(start), clamp(end.unwrap_or(r)));
    (a, b.max(a))
}

pub fn reshape_shape(input: &[usize], target: &[i64], allowzero: bool) -> Result<Vec<usize>> {
    let total = numel(input);
    let mut out = Vec::with_capacity(target.len());
    let mut infer = None;
    for (i, &d) in target.iter().enumerate() {
        match d {
            -1 => {
                ensure!(infer.is_none(), "reshape target {target:?} has two -1");
                infer = Some(i);
                out.push(1);
            }
            0 if !allowzero => {
                ensure!(i < input.len(), "reshape target {target:?} copies a missing axis");
                out.push(input[i]);
            }
            d if d >= 0 => out.push(d as usize),
            _ => bail!("reshape target {target:?} is invalid"),
        }
    }
    if let Some(i) = infer {
        let known: usize = out
            .iter()
            .enumerate()
            .filter(|(j, _)| *j != i)
            .map(|(_, d)| *d)
            .product();
        ensure!(
            known > 0 && total.is_multiple_of(known),
            "cannot reshape {input:?} to {target:?}"
        );
        out[i] = total / known;
    }
    ensure!(numel(&out) == total, "cannot reshape {input:?} to {target:?}");
    Ok(out)
}

pub fn squeeze_shape(input: &[usize], axes: Option<&[i64]>) -> Result<Vec<usize>> {
    match axes {
        None => Ok(input.iter().copied().filter(|d| *d != 1).collect()),
        Some(axes) => {
            let axes: Vec<usize> = axes.iter().map(|a| axis(*a, input.len())).collect::<Result<_>>()?;
            for &a in &axes {
                ensure!(input[a] == 1, "cannot squeeze axis {a} of {input:?}");
            }
            Ok(input
                .iter()
                .enumerate()
                .filter(|(i, _)| !axes.contains(i))
                .map(|(_, d)| *d)
                .collect())
        }
    }
}

pub fn unsqueeze_shape(input: &[usize], axes: &[i64]) -> Result<Vec<usize>> {
    let rank = input.len() + axes.len();
    let axes: Vec<usize> = axes.iter().map(|a| axis(*a, rank)).collect::<Result<_>>()?;
    let mut out = Vec::with_capacity(rank);
    let mut it = input.iter();
    for i in 0..rank {
        if axes.contains(&i) {
            out.push(1);
        } else {
            match it.next() {
                Some(d) => out.push(*d),
                None => bail!("unsqueeze axes {axes:?} do not fit {input:?}"),
            }
        }
    }
    Ok(out)
}

pub fn concat_shape(shapes: &[&[usize]], a: i64) -> Result<Vec<usize>> {
    let Some(first) = shapes.first() else {
        bail!("Concat has no inputs")
    };
    let a = axis(a, first.len())?;
    let mut out = first.to_vec();
    out[a] = 0;
    for s in shapes {
        ensure!(s.len() == first.len(), "Concat ranks differ");
        for (i, (x, y)) in s.iter().zip(first.iter()).enumerate() {
            ensure!(
                i == a || x == y,
                "Concat shapes {s:?} and {first:?} differ off axis {a}"
            );
        }
        out[a] += s[a];
    }
    Ok(out)
}

fn copy_typed(src: &Data, out: &mut Data, src_off: usize, dst_off: usize, len: usize) {
    match (src, out) {
        (Data::F32(s), Data::F32(d)) => d[dst_off..dst_off + len].copy_from_slice(&s[src_off..src_off + len]),
        (Data::I64(s), Data::I64(d)) => d[dst_off..dst_off + len].copy_from_slice(&s[src_off..src_off + len]),
        (Data::Bool(s), Data::Bool(d)) => d[dst_off..dst_off + len].copy_from_slice(&s[src_off..src_off + len]),
        _ => unreachable!("dtypes checked by the caller"),
    }
}

fn empty_like(ctx: &mut Ctx, like: &Data, len: usize) -> Data {
    match like {
        Data::F32(_) | Data::F16(_) => Data::F32(ctx.alloc(len)),
        Data::I64(_) => Data::I64(vec![0; len]),
        Data::Bool(_) => Data::Bool(vec![false; len]),
    }
}

pub fn concat(ctx: &mut Ctx, parts: &[&Tensor], a: i64, shape: Vec<usize>) -> Result<Tensor> {
    let a = axis(a, shape.len())?;
    ensure!(
        parts.iter().all(|p| p.dtype() == parts[0].dtype()),
        "Concat inputs differ in type"
    );
    let outer: usize = shape[..a].iter().product();
    let inner: usize = shape[a + 1..].iter().product();
    let row = shape[a] * inner;
    let mut data = empty_like(ctx, &parts[0].data, numel(&shape));
    let mut offset = 0;
    for p in parts {
        let chunk = p.shape[a] * inner;
        for o in 0..outer {
            copy_typed(&p.data, &mut data, o * chunk, o * row + offset, chunk);
        }
        offset += chunk;
    }
    Ok(Tensor { shape, data })
}

/// One axis of a slice: the first index, the step and the output length.
#[derive(Debug, Clone, Copy)]
pub struct SliceAxis {
    pub start: i64,
    pub step: i64,
    pub len: usize,
}

/// Opset-1 `starts`, `ends` and optional `axes` attributes.
pub type SliceAttrs = (Vec<i64>, Vec<i64>, Option<Vec<i64>>);

pub fn slice_params(attrs: Option<&SliceAttrs>, inputs: &[Option<Known>], shape: &[usize]) -> Result<Vec<SliceAxis>> {
    let value = |i: usize| -> Result<Option<Vec<i64>>> {
        match inputs.get(i) {
            Some(Some(k)) => match k.value() {
                Some(t) => Ok(Some(t.to_i64_vec()?)),
                None => bail!("Slice input {i} must be known before running"),
            },
            _ => Ok(None),
        }
    };
    let (starts, ends, axes, steps) = match attrs {
        Some((s, e, a)) => (s.clone(), e.clone(), a.clone(), None),
        None => match (value(1)?, value(2)?) {
            (Some(s), Some(e)) => (s, e, value(3)?, value(4)?),
            _ => bail!("Slice needs starts and ends"),
        },
    };
    let rank = shape.len();
    let axes = axes.unwrap_or_else(|| (0..starts.len() as i64).collect());
    let steps = steps.unwrap_or_else(|| vec![1; starts.len()]);
    ensure!(
        starts.len() == ends.len() && axes.len() == starts.len() && steps.len() == starts.len(),
        "Slice parameter lengths differ"
    );
    let mut out: Vec<SliceAxis> = shape
        .iter()
        .map(|d| SliceAxis {
            start: 0,
            step: 1,
            len: *d,
        })
        .collect();
    for i in 0..starts.len() {
        let a = axis(axes[i], rank)?;
        let dim = shape[a] as i64;
        let step = steps[i];
        ensure!(step != 0, "Slice step is zero");
        let clamp = |v: i64, lo: i64, hi: i64| {
            let v = if v < 0 { v.saturating_add(dim) } else { v };
            v.clamp(lo, hi)
        };
        let (start, end) = if step > 0 {
            (clamp(starts[i], 0, dim), clamp(ends[i], 0, dim))
        } else {
            (clamp(starts[i], 0, dim - 1), clamp(ends[i], -1, dim - 1))
        };
        let len = if step > 0 {
            ((end - start).max(0) + step - 1) / step
        } else {
            ((start - end).max(0) - step - 1) / -step
        };
        out[a] = SliceAxis {
            start,
            step,
            len: len as usize,
        };
    }
    Ok(out)
}

pub fn slice(ctx: &mut Ctx, x: &Tensor, params: &[SliceAxis]) -> Result<Tensor> {
    let shape: Vec<usize> = params.iter().map(|p| p.len).collect();
    let n = numel(&shape);
    let mut data = empty_like(ctx, &x.data, n);
    if n == 0 {
        return Ok(Tensor { shape, data });
    }
    let rank = shape.len();
    let mut in_strides = vec![1usize; rank];
    for i in (0..rank.saturating_sub(1)).rev() {
        in_strides[i] = in_strides[i + 1] * x.shape[i + 1];
    }
    let base: i64 = params.iter().zip(&in_strides).map(|(p, s)| p.start * *s as i64).sum();
    let steps: Vec<i64> = params
        .iter()
        .zip(&in_strides)
        .map(|(p, s)| p.step * *s as i64)
        .collect();
    let inner = shape[rank - 1];
    let contiguous = params[rank - 1].step == 1;
    let outer = n / inner;
    let mut index = vec![0usize; rank - 1];
    for o in 0..outer {
        let mut src = base;
        for (i, idx) in index.iter().enumerate() {
            src += *idx as i64 * steps[i];
        }
        if contiguous {
            copy_typed(&x.data, &mut data, src as usize, o * inner, inner);
        } else {
            for j in 0..inner {
                copy_typed(
                    &x.data,
                    &mut data,
                    (src + j as i64 * steps[rank - 1]) as usize,
                    o * inner + j,
                    1,
                );
            }
        }
        for axis in (0..rank - 1).rev() {
            index[axis] += 1;
            if index[axis] < shape[axis] {
                break;
            }
            index[axis] = 0;
        }
    }
    Ok(Tensor { shape, data })
}

pub fn gather(ctx: &mut Ctx, x: &Tensor, indices: &Tensor, a: i64, shape: Vec<usize>) -> Result<Tensor> {
    let a = axis(a, x.shape.len())?;
    let idx = indices.to_i64_vec()?;
    let dim = x.shape[a] as i64;
    let outer: usize = x.shape[..a].iter().product();
    let inner: usize = x.shape[a + 1..].iter().product();
    let mut data = empty_like(ctx, &x.data, numel(&shape));
    let mut dst = 0;
    for o in 0..outer {
        for &i in &idx {
            let i = if i < 0 { i + dim } else { i };
            ensure!((0..dim).contains(&i), "Gather index {i} is out of range for {dim}");
            copy_typed(&x.data, &mut data, (o * dim as usize + i as usize) * inner, dst, inner);
            dst += inner;
        }
    }
    Ok(Tensor { shape, data })
}

pub fn expand(ctx: &mut Ctx, x: &Tensor, shape: Vec<usize>) -> Result<Tensor> {
    let n = numel(&shape);
    let walk = Walk::new(&shape, &[&x.shape]);
    let inner = walk.inner();
    let s = walk.inner_strides()[0];
    macro_rules! fill {
        ($src:expr, $dst:expr) => {{
            let src = $src;
            for_each_run($dst, inner, &|index, run| {
                let o = walk.offsets(index)[0];
                for (j, d) in run.iter_mut().enumerate() {
                    *d = src[o + j * s];
                }
            });
        }};
    }
    let data = match &x.data {
        Data::F32(v) => {
            let mut out = ctx.alloc(n);
            fill!(v, &mut out);
            Data::F32(out)
        }
        Data::I64(v) => {
            let mut out = vec![0i64; n];
            fill!(v, &mut out);
            Data::I64(out)
        }
        Data::F16(_) => bail!("half-precision storage reached Expand"),
        Data::Bool(v) => {
            let mut out = vec![false; n];
            fill!(v, &mut out);
            Data::Bool(out)
        }
    };
    Ok(Tensor { shape, data })
}

pub fn pad_shape(input: &[usize], pads: &[i64], axes: Option<&Known>) -> Result<Vec<usize>> {
    let full = full_pads(
        input.len(),
        pads,
        axes.and_then(Known::value)
            .map(Tensor::to_i64_vec)
            .transpose()?
            .as_deref(),
    )?;
    let rank = input.len();
    input
        .iter()
        .enumerate()
        .map(|(i, d)| {
            let v = *d as i64 + full[i] + full[i + rank];
            usize::try_from(v).map_err(|_| crate::Error::new("Pad makes a negative dimension"))
        })
        .collect()
}

fn full_pads(rank: usize, pads: &[i64], axes: Option<&[i64]>) -> Result<Vec<i64>> {
    match axes {
        None => {
            ensure!(pads.len() == 2 * rank, "Pad has {} values for rank {rank}", pads.len());
            Ok(pads.to_vec())
        }
        Some(axes) => {
            ensure!(pads.len() == 2 * axes.len(), "Pad values do not fit its axes");
            let mut full = vec![0; 2 * rank];
            for (i, a) in axes.iter().enumerate() {
                let a = axis(*a, rank)?;
                full[a] = pads[i];
                full[a + rank] = pads[i + axes.len()];
            }
            Ok(full)
        }
    }
}

pub fn pad(
    ctx: &mut Ctx,
    x: &Tensor,
    pads: &[i64],
    axes: Option<&[i64]>,
    value: f32,
    shape: Vec<usize>,
) -> Result<Tensor> {
    let rank = x.shape.len();
    let full = full_pads(rank, pads, axes)?;
    ensure!(full.iter().all(|p| *p >= 0), "negative Pad values are not supported");
    let src = x.as_f32()?;
    let n = numel(&shape);
    let mut out = ctx.alloc(n);
    out.fill(value);
    if src.is_empty() {
        return Ok(Tensor::f32(shape, out));
    }
    let inner = x.shape[rank - 1];
    let outer = src.len() / inner;
    let mut out_strides = vec![1usize; rank];
    for i in (0..rank - 1).rev() {
        out_strides[i] = out_strides[i + 1] * shape[i + 1];
    }
    let mut index = vec![0usize; rank - 1];
    for o in 0..outer {
        let mut dst = full[rank - 1] as usize;
        for (i, idx) in index.iter().enumerate() {
            dst += (idx + full[i] as usize) * out_strides[i];
        }
        out[dst..dst + inner].copy_from_slice(&src[o * inner..(o + 1) * inner]);
        for axis in (0..rank - 1).rev() {
            index[axis] += 1;
            if index[axis] < x.shape[axis] {
                break;
            }
            index[axis] = 0;
        }
    }
    Ok(Tensor::f32(shape, out))
}

/// Transpose with adjacent axes that stay adjacent merged, copying whole rows when the last axis
/// stays last and blocking the copy when it moves.
pub fn transpose(ctx: &mut Ctx, x: &Tensor, perm: &[usize]) -> Result<Tensor> {
    let out_shape: Vec<usize> = perm.iter().map(|&p| x.shape[p]).collect();
    let n = numel(&out_shape);
    let (dims, perm) = merge_axes(&x.shape, perm);
    let rank = dims.len();
    let mut in_strides = vec![1usize; rank];
    for i in (0..rank.saturating_sub(1)).rev() {
        in_strides[i] = in_strides[i + 1] * dims[i + 1];
    }
    let shape: Vec<usize> = perm.iter().map(|&p| dims[p]).collect();
    let strides: Vec<usize> = perm.iter().map(|&p| in_strides[p]).collect();
    macro_rules! go {
        ($src:expr, $out:expr) => {{
            let src = $src;
            let out = $out;
            if rank <= 1 {
                out.copy_from_slice(src);
            } else {
                let inner = shape[rank - 1];
                let s_inner = strides[rank - 1];
                for_each_run(out, inner, &|index, run| {
                    let mut rest = index;
                    let mut base = 0;
                    for axis in (0..rank - 1).rev() {
                        base += (rest % shape[axis]) * strides[axis];
                        rest /= shape[axis];
                    }
                    if s_inner == 1 {
                        run.copy_from_slice(&src[base..base + inner]);
                    } else {
                        for (j, d) in run.iter_mut().enumerate() {
                            *d = src[base + j * s_inner];
                        }
                    }
                });
            }
        }};
    }
    let data = match &x.data {
        Data::F32(v) => {
            let mut out = ctx.alloc(n);
            if rank == 2 && n >= 4096 {
                transpose_2d(v, &mut out, dims[0], dims[1]);
            } else {
                go!(v.as_slice(), out.as_mut_slice());
            }
            Data::F32(out)
        }
        Data::F16(_) => bail!("half-precision storage reached Transpose"),
        Data::I64(v) => {
            let mut out = vec![0i64; n];
            go!(v.as_slice(), out.as_mut_slice());
            Data::I64(out)
        }
        Data::Bool(v) => {
            let mut out = vec![false; n];
            go!(v.as_slice(), out.as_mut_slice());
            Data::Bool(out)
        }
    };
    Ok(Tensor { shape: out_shape, data })
}

/// `out (cols × rows) = src (rows × cols)ᵀ` in cache-sized blocks, split across the pool.
fn transpose_2d(src: &[f32], out: &mut [f32], rows: usize, cols: usize) {
    const B: usize = 32;
    let band = B * rows;
    crate::pool::for_each_chunk_mut(out, band, &|chunk, piece| {
        let c0 = chunk * B;
        let cn = (piece.len() / rows).min(cols - c0);
        for r0 in (0..rows).step_by(B) {
            let rn = B.min(rows - r0);
            for c in 0..cn {
                let dst = &mut piece[c * rows + r0..c * rows + r0 + rn];
                for (r, d) in dst.iter_mut().enumerate() {
                    *d = src[(r0 + r) * cols + c0 + c];
                }
            }
        }
    });
}

/// Drops unit axes and merges input axes that stay adjacent and in order under `perm`.
fn merge_axes(shape: &[usize], perm: &[usize]) -> (Vec<usize>, Vec<usize>) {
    let keep: Vec<usize> = (0..shape.len()).filter(|&a| shape[a] != 1).collect();
    let perm: Vec<usize> = perm.iter().copied().filter(|p| shape[*p] != 1).collect();
    let mut groups: Vec<Vec<usize>> = Vec::new();
    for &p in &perm {
        match groups.last_mut() {
            Some(g)
                if *g.last().unwrap() + 1 == p || {
                    let last = *g.last().unwrap();
                    keep.iter().position(|&k| k == last).and_then(|i| keep.get(i + 1)) == Some(&p)
                } =>
            {
                g.push(p)
            }
            _ => groups.push(vec![p]),
        }
    }
    let mut order: Vec<usize> = (0..groups.len()).collect();
    // One group per axis run: a handful, so insertion sort, without compiling a `slice::sort` copy.
    for i in 1..order.len() {
        let mut j = i;
        while j > 0 && groups[order[j - 1]][0] > groups[order[j]][0] {
            order.swap(j - 1, j);
            j -= 1;
        }
    }
    let dims: Vec<usize> = order
        .iter()
        .map(|&g| groups[g].iter().map(|&a| shape[a]).product())
        .collect();
    let mut new_perm = vec![0; groups.len()];
    for (new_axis, &g) in order.iter().enumerate() {
        new_perm[g] = new_axis;
    }
    (dims, new_perm)
}

pub fn range(start: &Tensor, limit: &Tensor, delta: &Tensor) -> Result<Tensor> {
    match (&start.data, &limit.data, &delta.data) {
        (Data::I64(s), Data::I64(l), Data::I64(d)) => {
            let (s, l, d) = (s[0], l[0], d[0]);
            ensure!(d != 0, "Range delta is zero");
            let n = ((l - s) as f64 / d as f64).ceil().max(0.0) as usize;
            ensure!(n <= 1 << 24, "Range of {n} elements is too large");
            Ok(Tensor::i64(vec![n], (0..n as i64).map(|i| s + i * d).collect()))
        }
        (Data::F32(s), Data::F32(l), Data::F32(d)) => {
            let (s, l, d) = (s[0], l[0], d[0]);
            ensure!(d != 0.0, "Range delta is zero");
            let n = ((l - s) / d).ceil().max(0.0) as usize;
            ensure!(n <= 1 << 24, "Range of {n} elements is too large");
            Ok(Tensor::f32(vec![n], (0..n).map(|i| s + i as f32 * d).collect()))
        }
        _ => bail!("Range inputs must share an element type"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn iota(shape: &[usize]) -> Tensor {
        Tensor::f32(shape.to_vec(), (0..numel(shape)).map(|v| v as f32).collect())
    }

    fn naive_transpose(x: &Tensor, perm: &[usize]) -> Vec<f32> {
        let shape: Vec<usize> = perm.iter().map(|&p| x.shape[p]).collect();
        let rank = shape.len();
        let mut strides = vec![1usize; rank];
        for i in (0..rank.saturating_sub(1)).rev() {
            strides[i] = strides[i + 1] * x.shape[i + 1];
        }
        let src = x.as_f32().unwrap();
        (0..numel(&shape))
            .map(|mut flat| {
                let mut off = 0;
                for a in (0..rank).rev() {
                    off += (flat % shape[a]) * strides[perm[a]];
                    flat /= shape[a];
                }
                src[off]
            })
            .collect()
    }

    #[test]
    fn transposes_match_a_naive_index_walk() {
        let mut ctx = Ctx::default();
        for (shape, perm) in [
            (vec![2, 3, 4], vec![0, 2, 1]),
            (vec![1, 8, 12, 8, 12, 3], vec![0, 1, 3, 2, 4, 5]),
            (vec![4, 5, 3, 2, 6], vec![2, 0, 3, 1, 4]),
            (vec![70, 90], vec![1, 0]),
            (vec![3, 1, 5], vec![2, 1, 0]),
            (vec![2, 3, 4, 5], vec![0, 2, 3, 1]),
        ] {
            let x = iota(&shape);
            let got = transpose(&mut ctx, &x, &perm).unwrap();
            assert_eq!(got.as_f32().unwrap(), naive_transpose(&x, &perm), "{shape:?} {perm:?}");
        }
    }

    #[test]
    fn slices_clamp_and_step_both_ways() {
        let mut ctx = Ctx::default();
        let x = iota(&[4, 6]);
        let known = |v: Vec<i64>| Some(Known::Const(std::sync::Arc::new(Tensor::i64(vec![v.len()], v))));
        let inputs = vec![
            None,
            known(vec![1, i64::MAX]),
            known(vec![i64::MAX, 0]),
            known(vec![0, 1]),
            known(vec![2, -2]),
        ];
        let params = slice_params(None, &inputs, &x.shape).unwrap();
        let y = slice(&mut ctx, &x, &params).unwrap();
        assert_eq!(y.shape, [2, 3]);
        assert_eq!(y.as_f32().unwrap(), [11.0, 9.0, 7.0, 23.0, 21.0, 19.0]);
    }

    #[test]
    fn reshape_targets_resolve_zero_and_minus_one() {
        assert_eq!(reshape_shape(&[2, 3, 4], &[0, -1], false).unwrap(), [2, 12]);
        assert!(reshape_shape(&[2, 3], &[4, -1], false).is_err());
        assert!(reshape_shape(&[2, 3], &[-1, -1], false).is_err());
    }

    #[test]
    fn pads_and_gathers_place_values() {
        let mut ctx = Ctx::default();
        let x = iota(&[1, 2, 2]);
        let y = pad(&mut ctx, &x, &[0, 1, 0, 0, 0, 1], None, 0.0, vec![1, 3, 3]).unwrap();
        assert_eq!(y.as_f32().unwrap(), [0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 2.0, 3.0, 0.0]);
        let g = gather(
            &mut ctx,
            &iota(&[3, 2]),
            &Tensor::i64(vec![2], vec![2, -3]),
            0,
            vec![2, 2],
        )
        .unwrap();
        assert_eq!(g.as_f32().unwrap(), [4.0, 5.0, 0.0, 1.0]);
        assert!(gather(&mut ctx, &iota(&[3, 2]), &Tensor::i64(vec![1], vec![3]), 0, vec![1, 2]).is_err());
    }
}
