//! Arithmetic operators: matrix products, convolution, pooling, normalization, softmax and
//! reductions.

use super::broadcast::{self, for_each_run};
use super::layout::axis;
use super::{Arg, ConvAttrs, Ctx, Known, ReduceKind};
use crate::error::{Result, bail, ensure};
use crate::gemm::{self, Act, Bias, Columns, Epilogue, Packed, Strided};
use crate::math;
use crate::pool;
use crate::tensor::{Tensor, numel};

pub fn matmul_shape(a: &[usize], b: &[usize]) -> Result<Vec<usize>> {
    ensure!(!a.is_empty() && !b.is_empty(), "MatMul of a scalar");
    let (a2, b2) = (promote_a(a), promote_b(b));
    let (m, k) = (a2[a2.len() - 2], a2[a2.len() - 1]);
    let (kb, n) = (b2[b2.len() - 2], b2[b2.len() - 1]);
    ensure!(k == kb, "MatMul depths {k} and {kb} differ ({a:?} × {b:?})");
    let mut out = broadcast::shape(&a2[..a2.len() - 2], &b2[..b2.len() - 2])?;
    if a.len() > 1 {
        out.push(m);
    }
    if b.len() > 1 {
        out.push(n);
    }
    Ok(out)
}

fn promote_a(a: &[usize]) -> Vec<usize> {
    if a.len() == 1 { vec![1, a[0]] } else { a.to_vec() }
}

fn promote_b(b: &[usize]) -> Vec<usize> {
    if b.len() == 1 { vec![b[0], 1] } else { b.to_vec() }
}

fn batch_offsets(shape: &[usize], batch: &[usize], matrix: usize) -> Vec<usize> {
    let own = &shape[..shape.len() - 2];
    let walk = broadcast::Walk::new(batch, &[own]);
    let total: usize = batch.iter().product();
    let inner = walk.inner();
    let stride = walk.inner_strides()[0];
    (0..total)
        .map(|i| (walk.offsets(i / inner)[0] + (i % inner) * stride) * matrix)
        .collect()
}

pub fn matmul(ctx: &mut Ctx, a: &Tensor, b: &Tensor, out_shape: &[usize]) -> Result<Tensor> {
    let (a2, b2) = (promote_a(&a.shape), promote_b(&b.shape));
    let (m, k) = (a2[a2.len() - 2], a2[a2.len() - 1]);
    let n = b2[b2.len() - 1];
    let batch = broadcast::shape(&a2[..a2.len() - 2], &b2[..b2.len() - 2])?;
    let a_off = batch_offsets(&a2, &batch, m * k);
    let b_off = batch_offsets(&b2, &batch, k * n);
    let (x, y) = (a.as_f32()?, b.as_f32()?);
    let mut out = ctx.alloc(numel(out_shape));
    let one = |i: usize, dst: &mut [f32]| {
        let xa = Strided {
            data: &x[a_off[i]..a_off[i] + m * k],
            rs: k,
            cs: 1,
        };
        let yb = Strided {
            data: &y[b_off[i]..b_off[i] + k * n],
            rs: n,
            cs: 1,
        };
        gemm::gemm_ab(xa, yb, m, n, k, dst, n);
    };
    if m * n == 0 {
        return Ok(Tensor::f32(out_shape.to_vec(), out));
    }
    if a_off.len() >= pool::width() {
        pool::for_each_chunk_mut(&mut out, m * n, &one);
    } else {
        for (i, dst) in out.chunks_mut(m * n).enumerate() {
            one(i, dst);
        }
    }
    Ok(Tensor::f32(out_shape.to_vec(), out))
}

pub fn gemm(
    ctx: &mut Ctx,
    a: &Tensor,
    b: &Tensor,
    c: Option<&Tensor>,
    (alpha, beta): (f32, f32),
    (trans_a, trans_b): (bool, bool),
) -> Result<Tensor> {
    let (x, y) = (a.as_f32()?, b.as_f32()?);
    let (m, k) = if trans_a {
        (a.shape[1], a.shape[0])
    } else {
        (a.shape[0], a.shape[1])
    };
    let n = if trans_b { b.shape[0] } else { b.shape[1] };
    let xa = if trans_a {
        Strided { data: x, rs: 1, cs: m }
    } else {
        Strided { data: x, rs: k, cs: 1 }
    };
    let yb = if trans_b {
        Strided { data: y, rs: 1, cs: k }
    } else {
        Strided { data: y, rs: n, cs: 1 }
    };
    let mut out = ctx.alloc(m * n);
    gemm::gemm_ab(xa, yb, m, n, k, &mut out, n);
    if alpha != 1.0 {
        out.iter_mut().for_each(|v| *v *= alpha);
    }
    if let Some(c) = c {
        let cv = c.as_f32()?;
        let shape = [m, n];
        let mut sum = vec![0f32; m * n];
        broadcast::binary(&out, &shape, cv, &c.shape, &mut sum, &shape, |v, c| v + beta * c);
        out.copy_from_slice(&sum);
    }
    Ok(Tensor::f32(vec![m, n], out))
}

/// Activation fused into a matrix product or convolution.
#[derive(Debug, Clone)]
pub enum FusedAct {
    None,
    Relu,
    Prelu(Vec<f32>),
}

/// `y = x · W + bias`, with `W` packed once at load.
#[derive(Debug)]
pub struct LinearWeights {
    pub k: usize,
    pub n: usize,
    pub weight: Packed,
    pub bias: Option<Vec<f32>>,
    pub act: FusedAct,
}

impl LinearWeights {
    /// `w` is `k × n` with element `(p, j)` at `w[p·rs + j·cs]`.
    pub fn new(w: &[f32], k: usize, n: usize, rs: usize, cs: usize, bias: Option<Vec<f32>>) -> Self {
        Self {
            k,
            n,
            weight: gemm::pack_b(w, k, n, rs, cs),
            bias,
            act: FusedAct::None,
        }
    }

    /// Weights already packed for the B role.
    pub fn packed(weight: Packed, k: usize, n: usize, bias: Option<Vec<f32>>) -> Self {
        Self {
            k,
            n,
            weight,
            bias,
            act: FusedAct::None,
        }
    }

    /// [`Self::new`] for a half-precision weight, which stays half precision in memory.
    pub fn new_half(w: &[u16], k: usize, n: usize, rs: usize, cs: usize, bias: Option<Vec<f32>>) -> Self {
        Self {
            k,
            n,
            weight: gemm::pack_b_half(w, k, n, rs, cs),
            bias,
            act: FusedAct::None,
        }
    }

    /// The scratch [`Self::run`] takes for an input of `len` floats.
    pub fn scratch(&self, len: usize) -> Vec<usize> {
        vec![gemm::gemm_a_scratch_len(len / self.k.max(1), &self.weight)]
    }

    pub fn run(&self, ctx: &mut Ctx, x: &Tensor, shape: Vec<usize>) -> Result<Tensor> {
        let data = x.as_f32()?;
        let m = data.len() / self.k.max(1);
        let mut out = ctx.alloc(m * self.n);
        let epilogue = Epilogue {
            accumulate: false,
            bias: self.bias.as_deref().map_or(Bias::None, Bias::Col),
            act: match &self.act {
                FusedAct::None => Act::None,
                FusedAct::Relu => Act::Relu,
                FusedAct::Prelu(s) => Act::PreluCol(s),
            },
        };
        let scratch = ctx.alloc(gemm::gemm_a_scratch_len(m, &self.weight));
        let scratch = gemm::gemm_a_in(
            Strided {
                data,
                rs: self.k,
                cs: 1,
            },
            m,
            &self.weight,
            &mut out,
            self.n,
            &epilogue,
            scratch,
        );
        ctx.give_back(scratch);
        Ok(Tensor::f32(shape, out))
    }
}

#[derive(Debug)]
enum ConvKernel {
    /// One packed `co/g × (ci/g·kh·kw)` matrix per group.
    Gemm(Vec<Packed>),
    /// `co == ci == group`: the raw `c × kh·kw` taps.
    Depthwise(Vec<f32>),
}

#[derive(Debug)]
pub struct ConvWeights {
    pub attrs: ConvAttrs,
    packed: Option<ConvPacked>,
    /// The node's second input is added to the product before the bias (a fused `Conv → Add`).
    pub residual: bool,
}

#[derive(Debug)]
struct ConvPacked {
    co: usize,
    ci: usize,
    kernel: ConvKernel,
    bias: Option<Vec<f32>>,
    act: FusedAct,
}

struct Geometry {
    c: usize,
    h: usize,
    w: usize,
    kh: usize,
    kw: usize,
    oh: usize,
    ow: usize,
    sh: usize,
    sw: usize,
    dh: usize,
    dw: usize,
    pt: usize,
    pl: usize,
}

impl ConvWeights {
    pub fn unpacked(attrs: ConvAttrs) -> Self {
        Self {
            attrs,
            packed: None,
            residual: false,
        }
    }

    /// Packs a constant `co × ci/g × kh × kw` weight for this convolution.
    pub fn packed(mut attrs: ConvAttrs, weight: &Tensor, bias: Option<Vec<f32>>, act: FusedAct) -> Result<Self> {
        ensure!(
            weight.shape.len() == 4,
            "only 2-D convolutions are supported (weight {:?})",
            weight.shape
        );
        let w = weight.as_f32()?;
        let (co, cig, kh, kw) = (weight.shape[0], weight.shape[1], weight.shape[2], weight.shape[3]);
        if attrs.kernel.is_empty() {
            attrs.kernel = vec![kh, kw];
        }
        ensure!(
            attrs.kernel == [kh, kw] && attrs.strides.len() == 2,
            "Conv kernel_shape disagrees with its weight"
        );
        let g = attrs.group;
        ensure!(
            co % g == 0 && co > 0,
            "Conv output channels {co} do not split into {g} groups"
        );
        let ci = cig * g;
        let kernel = if g == ci && g == co && cig == 1 {
            ConvKernel::Depthwise(w.to_vec())
        } else {
            let (cog, depth) = (co / g, cig * kh * kw);
            ConvKernel::Gemm(
                (0..g)
                    .map(|gi| gemm::pack_a(&w[gi * cog * depth..(gi + 1) * cog * depth], cog, depth, depth, 1))
                    .collect(),
            )
        };
        if let Some(b) = &bias {
            ensure!(b.len() == co, "Conv bias has {} values for {co} channels", b.len());
        }
        if let FusedAct::Prelu(s) = &act {
            ensure!(
                s.len() == co,
                "Conv activation slope has {} values for {co} channels",
                s.len()
            );
        }
        Ok(Self {
            attrs,
            packed: Some(ConvPacked {
                co,
                ci,
                kernel,
                bias,
                act,
            }),
            residual: false,
        })
    }

    pub fn output_shape(&self, x: &[usize], weight: Option<&[usize]>) -> Result<Vec<usize>> {
        ensure!(x.len() == 4, "only 2-D convolutions are supported (input {x:?})");
        let (co, ci, kh, kw) = match (&self.packed, weight) {
            (Some(p), _) => (p.co, p.ci, self.attrs.kernel[0], self.attrs.kernel[1]),
            (None, Some(w)) if w.len() == 4 => (w[0], w[1] * self.attrs.group, w[2], w[3]),
            _ => bail!("Conv weight must be a 4-D tensor"),
        };
        ensure!(x[1] == ci, "Conv expects {ci} input channels, got {}", x[1]);
        let a = &self.attrs;
        let dim = |i: usize, k: usize| -> Result<usize> {
            let span = a.dilations[i] * (k - 1) + 1;
            let padded = x[2 + i] + a.pads[i] + a.pads[i + 2];
            ensure!(padded >= span, "Conv kernel is larger than its padded input");
            Ok((padded - span) / a.strides[i] + 1)
        };
        Ok(vec![x[0], co, dim(0, kh)?, dim(1, kw)?])
    }

    /// The patch buffers [`Self::run`] takes, one after another, for input shape `x` and output
    /// `out` on a pool `width` threads wide; `None` for weights only known at run time.
    pub fn scratch(&self, x: &[usize], out: &[usize], width: usize) -> Option<Vec<usize>> {
        let packed = self.packed.as_ref()?;
        let ConvKernel::Gemm(groups) = &packed.kernel else {
            return Some(Vec::new());
        };
        let plane_out = out[2] * out[3];
        let mut scratch = Vec::new();
        for _ in 0..x[0] {
            for wg in groups {
                if !column_blocks(wg, plane_out, width) {
                    scratch.push(Packed::buffer_len(plane_out, wg.depth, gemm::b_panel_for(wg)));
                }
            }
        }
        Some(scratch)
    }

    pub fn run(
        &self,
        ctx: &mut Ctx,
        x: &Tensor,
        weight: Option<&Tensor>,
        bias: Option<&Tensor>,
        residual: Option<Arg<'_>>,
        shape: Vec<usize>,
    ) -> Result<Tensor> {
        let runtime;
        let packed = match &self.packed {
            Some(p) => p,
            None => {
                let w = weight.ok_or_else(|| crate::Error::new("Conv has no weight"))?;
                let b = bias.map(|b| b.as_f32().map(<[f32]>::to_vec)).transpose()?;
                runtime = Self::packed(self.attrs.clone(), w, b, FusedAct::None)?;
                return runtime.run(ctx, x, None, None, None, shape);
            }
        };
        let a = &self.attrs;
        let geo = Geometry {
            c: x.shape[1],
            h: x.shape[2],
            w: x.shape[3],
            kh: a.kernel[0],
            kw: a.kernel[1],
            oh: shape[2],
            ow: shape[3],
            sh: a.strides[0],
            sw: a.strides[1],
            dh: a.dilations[0],
            dw: a.dilations[1],
            pt: a.pads[0],
            pl: a.pads[1],
        };
        let src = x.as_f32()?;
        let (n, co) = (x.shape[0], packed.co);
        let plane_in = geo.c * geo.h * geo.w;
        let plane_out = geo.oh * geo.ow;
        let accumulate = residual.is_some();
        let mut out = match residual {
            None => ctx.alloc(n * co * plane_out),
            Some(z) => {
                ensure!(
                    z.t().shape == shape && matches!(packed.kernel, ConvKernel::Gemm(_)),
                    "Conv residual {:?} does not match its output {shape:?}",
                    z.t().shape
                );
                match z.take_f32() {
                    Ok((_, v)) => v,
                    Err(z) => z.t().as_f32()?.to_vec(),
                }
            }
        };
        let act = match &packed.act {
            FusedAct::None => Act::None,
            FusedAct::Relu => Act::Relu,
            FusedAct::Prelu(s) => Act::PreluRow(s),
        };
        match &packed.kernel {
            ConvKernel::Depthwise(taps) => {
                depthwise(src, &mut out, taps, packed.bias.as_deref(), &act, &geo, n);
            }
            ConvKernel::Gemm(groups) => {
                let g = groups.len();
                let (cig, cog) = (geo.c / g, co / g);
                for img in 0..n {
                    for (gi, wg) in groups.iter().enumerate() {
                        let xs = &src[img * plane_in + gi * cig * geo.h * geo.w
                            ..img * plane_in + (gi + 1) * cig * geo.h * geo.w];
                        let epilogue = Epilogue {
                            accumulate,
                            bias: packed
                                .bias
                                .as_deref()
                                .map_or(Bias::None, |b| Bias::Row(&b[gi * cog..(gi + 1) * cog])),
                            act: match act {
                                Act::PreluRow(s) => Act::PreluRow(&s[gi * cog..(gi + 1) * cog]),
                                other => other,
                            },
                        };
                        let dst = &mut out[(img * co + gi * cog) * plane_out..(img * co + (gi + 1) * cog) * plane_out];
                        if column_blocks(wg, plane_out, pool::width()) {
                            let fill =
                                |j0: usize, j1: usize, rows: &mut [f32]| im2col_block(xs, cig, &geo, j0, j1, rows);
                            let columns = if geo.is_pointwise() {
                                Columns::Rows {
                                    data: xs,
                                    ld: plane_out,
                                }
                            } else {
                                Columns::Fill(&fill)
                            };
                            gemm::gemm_columns(wg, plane_out, columns, dst, plane_out, &epilogue);
                            continue;
                        }
                        let nr = gemm::b_panel_for(wg);
                        let buffer = ctx.alloc(Packed::buffer_len(plane_out, wg.depth, nr));
                        let patches = im2col(buffer, xs, cig, &geo, nr);
                        gemm::gemm(wg, &patches, dst, plane_out, &epilogue);
                        if let Some(buffer) = patches.into_buffer() {
                            ctx.give_back(buffer);
                        }
                    }
                }
            }
        }
        Ok(Tensor::f32(shape, out))
    }
}

impl Geometry {
    fn is_pointwise(&self) -> bool {
        self.kh == 1
            && self.kw == 1
            && self.sh == 1
            && self.sw == 1
            && self.pt == 0
            && self.pl == 0
            && self.oh == self.h
            && self.ow == self.w
    }
}

/// Whether a group's product builds its patches a column block at a time instead of all at once.
fn column_blocks(wg: &Packed, plane_out: usize, width: usize) -> bool {
    wg.len * wg.depth <= COLUMN_BLOCK_WEIGHTS && plane_out.div_ceil(gemm::b_panel_for(wg)) >= 4 * width
}

/// Weights (output channels × patch depth) small enough to stay cached while column blocks of the
/// patches are built and consumed one at a time; larger convolutions, and those with too few
/// output positions to split across the pool by column alone, build every patch first.
const COLUMN_BLOCK_WEIGHTS: usize = 64 * 1024;

/// Columns `j0..j1` (output positions in row-major order) of the patch matrix: row
/// `(c, ky, kx)` of `rows`, `j1 - j0` floats long.
fn im2col_block(x: &[f32], c: usize, g: &Geometry, j0: usize, j1: usize, rows: &mut [f32]) {
    let width = j1 - j0;
    for kx in 0..g.kw {
        // Output columns whose tap `kx` lands inside the input row: `lo..hi`.
        let reach = kx * g.dw;
        let lo = g.pl.saturating_sub(reach).div_ceil(g.sw).min(g.ow);
        let hi = (g.pl + g.w)
            .checked_sub(reach)
            .map_or(0, |room| room.div_ceil(g.sw))
            .clamp(lo, g.ow);
        for ci in 0..c {
            let plane = &x[ci * g.h * g.w..(ci + 1) * g.h * g.w];
            for ky in 0..g.kh {
                let row = (ci * g.kh + ky) * g.kw + kx;
                let dst = &mut rows[row * width..(row + 1) * width];
                let mut j = j0;
                while j < j1 {
                    let (oy, ox0) = (j / g.ow, j % g.ow);
                    let len = (g.ow - ox0).min(j1 - j);
                    let run = &mut dst[j - j0..j - j0 + len];
                    j += len;
                    let iy = (oy * g.sh + ky * g.dh).wrapping_sub(g.pt);
                    let (first, last) = (lo.clamp(ox0, ox0 + len), hi.clamp(ox0, ox0 + len));
                    if iy >= g.h || first == last {
                        run.fill(0.0);
                        continue;
                    }
                    run[..first - ox0].fill(0.0);
                    run[last - ox0..].fill(0.0);
                    let line = &plane[iy * g.w..(iy + 1) * g.w];
                    let start = first * g.sw + reach - g.pl;
                    let run = &mut run[first - ox0..last - ox0];
                    match g.sw {
                        1 => run.copy_from_slice(&line[start..start + run.len()]),
                        2 => {
                            let (pairs, _) = line[start..].as_chunks::<2>();
                            for (d, pair) in run.iter_mut().zip(pairs) {
                                *d = pair[0];
                            }
                            if pairs.len() < run.len() {
                                run[pairs.len()] = line[start + 2 * pairs.len()];
                            }
                        }
                        sw => {
                            for (d, v) in run.iter_mut().zip(line[start..].iter().step_by(sw)) {
                                *d = *v;
                            }
                        }
                    }
                }
            }
        }
    }
}

/// The convolution's input patches as a packed `B` operand: row `(c, ky, kx)`, column `(oy, ox)`.
fn im2col(buffer: Vec<f32>, x: &[f32], c: usize, g: &Geometry, nr: usize) -> Packed {
    let p = g.oh * g.ow;
    let depth = c * g.kh * g.kw;
    if g.is_pointwise() {
        let mut packed = Packed::in_buffer(buffer, p, depth, nr);
        gemm::pack_into(Strided { data: x, rs: 1, cs: p }, p, depth, nr, packed.panels_mut());
        return packed;
    }
    let panels = p.div_ceil(nr);
    let mut packed = Packed::in_buffer(buffer, p, depth, nr);
    let data = packed.panels_mut();
    let per_panel = depth * nr;
    let per_chunk = pool::chunk_len(panels, 1);
    pool::for_each_chunk_mut(data, per_chunk * per_panel, &|chunk, piece| {
        let mut spans = Vec::new();
        for (j, panel) in piece.chunks_mut(per_panel).enumerate() {
            let j0 = (chunk * per_chunk + j) * nr;
            let cols = nr.min(p - j0);
            // Runs of the panel's columns that share an output row: (first column, oy, first ox, length).
            let mut runs = [(0usize, 0usize, 0usize, 0usize); 32];
            let mut count = 0;
            let mut r = 0;
            while r < cols {
                let (oy, ox) = ((j0 + r) / g.ow, (j0 + r) % g.ow);
                let len = (g.ow - ox).min(cols - r);
                runs[count] = (r, oy, ox, len);
                count += 1;
                r += len;
            }
            // Per run and kernel column: the run's valid columns `first..last` and where they start in
            // the input row. They do not depend on the channel or kernel row.
            spans.clear();
            spans.resize(count * g.kw, (0usize, 0usize, 0usize));
            for (i, &(_, _, ox0, len)) in runs[..count].iter().enumerate() {
                for kx in 0..g.kw {
                    let at = ox0 * g.sw + kx * g.dw;
                    let first = g.pl.saturating_sub(at).div_ceil(g.sw).min(len);
                    let last = (g.pl + g.w)
                        .checked_sub(at)
                        .map_or(0, |room| room.div_ceil(g.sw))
                        .clamp(first, len);
                    spans[i * g.kw + kx] = (first, last, (at + first * g.sw).saturating_sub(g.pl));
                }
            }
            for ci in 0..c {
                let plane = &x[ci * g.h * g.w..(ci + 1) * g.h * g.w];
                for ky in 0..g.kh {
                    for kx in 0..g.kw {
                        let row = (ci * g.kh + ky) * g.kw + kx;
                        let dst = &mut panel[row * nr..row * nr + nr];
                        dst[cols..].fill(0.0);
                        for (i, &(r0, oy, _, len)) in runs[..count].iter().enumerate() {
                            let dst = &mut dst[r0..r0 + len];
                            let iy = (oy * g.sh + ky * g.dh).wrapping_sub(g.pt);
                            let (first, last, start) = spans[i * g.kw + kx];
                            if iy >= g.h || first == last {
                                dst.fill(0.0);
                                continue;
                            }
                            dst[..first].fill(0.0);
                            dst[last..].fill(0.0);
                            let line = &plane[iy * g.w..(iy + 1) * g.w];
                            if g.sw == 1 {
                                dst[first..last].copy_from_slice(&line[start..start + last - first]);
                            } else {
                                for (d, v) in dst[first..last].iter_mut().zip(line[start..].iter().step_by(g.sw)) {
                                    *d = *v;
                                }
                            }
                        }
                    }
                }
            }
        }
    });
    packed
}

thread_local! {
    /// A depthwise convolution's zero-padded input plane, kept between calls.
    /// The plane and the `(ph, pw, pt, pl, h, w)` its zero border was laid out for.
    static PADDED: std::cell::RefCell<(Vec<f32>, [usize; 6])> = const { std::cell::RefCell::new((Vec::new(), [0; 6])) };
}

/// Each output is the sum of its taps' products in kernel row-major order, fused, with the bias
/// added last: the order ONNX Runtime's CPU kernels use, so results stay as close to it as they can.
fn depthwise(src: &[f32], out: &mut [f32], taps: &[f32], bias: Option<&[f32]>, act: &Act<'_>, g: &Geometry, n: usize) {
    let plane_out = g.oh * g.ow;
    let planes = n * g.c;
    let direct = (g.kh, g.kw, g.sh, g.sw, g.dh, g.dw) == (3, 3, 1, 1, 1, 1) && g.pt <= 1 && g.pl <= 1;
    let per_chunk = pool::chunk_len(planes, 1);
    pool::for_each_chunk_mut(
        &mut out[..planes * plane_out],
        per_chunk * plane_out,
        &|chunk, piece| {
            for (j, dst) in piece.chunks_mut(plane_out).enumerate() {
                let index = chunk * per_chunk + j;
                let c = index % g.c;
                let plane = &src[index * g.h * g.w..(index + 1) * g.h * g.w];
                let b = bias.map_or(0.0, |b| b[c]);
                let w = &taps[c * g.kh * g.kw..(c + 1) * g.kh * g.kw];
                let finish = |row: &mut [f32]| match act {
                    Act::None => row.iter_mut().for_each(|v| *v += b),
                    Act::Relu => row.iter_mut().for_each(|v| *v = (*v + b).max(0.0)),
                    Act::PreluRow(s) | Act::PreluCol(s) => {
                        let s = s[c];
                        row.iter_mut().for_each(|v| {
                            let v0 = *v + b;
                            *v = if v0 < 0.0 { v0 * s } else { v0 };
                        });
                    }
                };
                if direct {
                    depthwise_3x3(plane, dst, w.try_into().expect("nine taps"), g, &finish);
                } else {
                    depthwise_padded(plane, dst, w, g, &finish);
                }
            }
        },
    );
}

/// A 3×3, stride 1 depthwise plane with at most one row and column of padding before, read
/// straight from the input: rows outside it read as zeros, and the outputs whose taps reach past
/// a side edge are computed one by one.
fn depthwise_3x3(plane: &[f32], dst: &mut [f32], w: &[f32; 9], g: &Geometry, finish: &dyn Fn(&mut [f32])) {
    let zeros = vec![0f32; g.w];
    let w0 = w[0];
    // Outputs `lo..hi` read input columns `ox - pl .. ox - pl + 3`, all inside the row.
    let lo = g.pl.min(g.ow);
    let hi = (g.w + g.pl).saturating_sub(2).clamp(lo, g.ow);
    for (oy, row) in dst.chunks_exact_mut(g.ow).enumerate() {
        let line = |ky: usize| {
            let iy = (oy + ky).wrapping_sub(g.pt);
            if iy < g.h {
                &plane[iy * g.w..(iy + 1) * g.w]
            } else {
                &zeros[..]
            }
        };
        let rows = [line(0), line(1), line(2)];
        let at = |ky: usize, ox: usize, kx: usize| {
            let ix = (ox + kx).wrapping_sub(g.pl);
            if ix < g.w { rows[ky][ix] } else { 0.0 }
        };
        for ox in (0..lo).chain(hi..g.ow) {
            let mut v = w0 * at(0, ox, 0);
            for (t, wt) in w.iter().enumerate().skip(1) {
                v = wt.mul_add(at(t / 3, ox, t % 3), v);
            }
            row[ox] = v;
        }
        if hi > lo {
            let (first, count) = (lo - g.pl, hi - lo);
            let s = |t: usize| &rows[t / 3][first + t % 3..first + t % 3 + count];
            let taps: [&[f32]; 9] = std::array::from_fn(s);
            let out = &mut row[lo..hi];
            let (blocks, _) = out.as_chunks_mut::<LANES>();
            for (n, block) in blocks.iter_mut().enumerate() {
                *block = taps_block(&taps, w, n * LANES);
            }
            for i in count / LANES * LANES..count {
                let mut v = w0 * taps[0][i];
                for (wt, tap) in w.iter().zip(taps).skip(1) {
                    v = wt.mul_add(tap[i], v);
                }
                out[i] = v;
            }
        }
        finish(row);
    }
}

const LANES: usize = 16;

/// Outputs `i..i + LANES` of a 3×3 row, as independent chains the core can overlap.
#[inline(always)]
fn taps_block(taps: &[&[f32]; 9], w: &[f32; 9], i: usize) -> [f32; LANES] {
    let at = |t: &[f32]| -> [f32; LANES] { t[i..i + LANES].try_into().expect("a full block") };
    let mut v = at(taps[0]).map(|x| w[0] * x);
    for (wt, tap) in w.iter().zip(taps).skip(1) {
        for (v, a) in v.iter_mut().zip(at(tap)) {
            *v = wt.mul_add(a, *v);
        }
    }
    v
}

/// Any other depthwise plane, through this thread's zero-padded copy of the input.
fn depthwise_padded(plane: &[f32], dst: &mut [f32], w: &[f32], g: &Geometry, finish: &dyn Fn(&mut [f32])) {
    let (ph, pw) = (
        (g.pt + g.h).max((g.oh - 1) * g.sh + (g.kh - 1) * g.dh + 1),
        (g.pl + g.w).max((g.ow - 1) * g.sw + (g.kw - 1) * g.dw + 1),
    );
    PADDED.with_borrow_mut(|(padded, layout)| {
        let wanted = [ph, pw, g.pt, g.pl, g.h, g.w];
        if padded.len() < ph * pw {
            padded.resize(ph * pw, 0.0);
        }
        let padded = &mut padded[..ph * pw];
        if *layout != wanted {
            padded[..g.pt * pw].fill(0.0);
            padded[(g.pt + g.h) * pw..].fill(0.0);
            for line in padded[g.pt * pw..(g.pt + g.h) * pw].chunks_mut(pw) {
                line[..g.pl].fill(0.0);
                line[g.pl + g.w..].fill(0.0);
            }
            *layout = wanted;
        }
        for y in 0..g.h {
            padded[(y + g.pt) * pw + g.pl..][..g.w].copy_from_slice(&plane[y * g.w..(y + 1) * g.w]);
        }
        let fma = |row: &mut [f32], tap: f32, line: &[f32]| {
            let line = &line[..row.len()];
            for (o, v) in row.iter_mut().zip(line) {
                *o = tap.mul_add(*v, *o);
            }
        };
        let halving = g.sw == 2 && g.dw == 1;
        let mut halves = vec![0f32; if halving { pw.div_ceil(2) * 2 } else { 0 }];
        for (oy, row) in dst.chunks_exact_mut(g.ow).enumerate() {
            row.fill(0.0);
            for ky in 0..g.kh {
                let base = (oy * g.sh + ky * g.dh) * pw;
                if halving {
                    let (even, odd) = halves.split_at_mut(pw.div_ceil(2));
                    let (pairs, last) = padded[base..base + pw].as_chunks::<2>();
                    for ((e, o), pair) in even.iter_mut().zip(odd.iter_mut()).zip(pairs) {
                        (*e, *o) = (pair[0], pair[1]);
                    }
                    if let [v] = last {
                        even[pairs.len()] = *v;
                    }
                    for kx in 0..g.kw {
                        let half = if kx % 2 == 0 { &even[..] } else { &odd[..] };
                        fma(row, w[ky * g.kw + kx], &half[kx / 2..]);
                    }
                    continue;
                }
                for kx in 0..g.kw {
                    let tap = w[ky * g.kw + kx];
                    let line = &padded[base + kx * g.dw..];
                    if g.sw == 1 {
                        fma(row, tap, line);
                    } else {
                        for (ox, o) in row.iter_mut().enumerate() {
                            *o = tap.mul_add(line[ox * g.sw], *o);
                        }
                    }
                }
            }
            finish(row);
        }
    });
}

pub fn pool_shape(x: &[usize], a: &ConvAttrs, ceil: bool) -> Result<Vec<usize>> {
    ensure!(x.len() == 4 && a.kernel.len() == 2, "only 2-D pooling is supported");
    let dim = |i: usize| -> Result<usize> {
        let span = a.dilations[i] * (a.kernel[i] - 1) + 1;
        let padded = x[2 + i] + a.pads[i] + a.pads[i + 2];
        ensure!(padded >= span, "pool window is larger than its input");
        let steps = padded - span;
        Ok(if ceil {
            steps.div_ceil(a.strides[i])
        } else {
            steps / a.strides[i]
        } + 1)
    };
    Ok(vec![x[0], x[1], dim(0)?, dim(1)?])
}

pub fn max_pool(ctx: &mut Ctx, x: &Tensor, a: &ConvAttrs, shape: Vec<usize>) -> Result<Tensor> {
    let src = x.as_f32()?;
    let (h, w) = (x.shape[2], x.shape[3]);
    let (oh, ow) = (shape[2], shape[3]);
    let mut out = ctx.alloc(numel(&shape));
    let halving = a.kernel[..] == [2, 2]
        && a.strides[..] == [2, 2]
        && a.dilations[..] == [1, 1]
        && a.pads.iter().all(|p| *p == 0)
        && 2 * oh <= h
        && 2 * ow <= w;
    if halving {
        for_each_run(&mut out, oh * ow, &|index, dst| {
            let plane = &src[index * h * w..(index + 1) * h * w];
            for (oy, row) in dst.chunks_mut(ow).enumerate() {
                let top = plane[2 * oy * w..][..2 * ow].as_chunks::<2>().0;
                let bottom = plane[(2 * oy + 1) * w..][..2 * ow].as_chunks::<2>().0;
                for ((d, t), b) in row.iter_mut().zip(top).zip(bottom) {
                    *d = t[0].max(t[1]).max(b[0].max(b[1]));
                }
            }
        });
        return Ok(Tensor::f32(shape, out));
    }
    for_each_run(&mut out, oh * ow, &|index, dst| {
        let plane = &src[index * h * w..(index + 1) * h * w];
        for oy in 0..oh {
            for ox in 0..ow {
                let mut best = f32::NEG_INFINITY;
                for ky in 0..a.kernel[0] {
                    let iy = (oy * a.strides[0] + ky * a.dilations[0]).wrapping_sub(a.pads[0]);
                    if iy >= h {
                        continue;
                    }
                    for kx in 0..a.kernel[1] {
                        let ix = (ox * a.strides[1] + kx * a.dilations[1]).wrapping_sub(a.pads[1]);
                        if ix < w {
                            best = best.max(plane[iy * w + ix]);
                        }
                    }
                }
                dst[oy * ow + ox] = best;
            }
        }
    });
    Ok(Tensor::f32(shape, out))
}

pub fn global_average_pool(ctx: &mut Ctx, x: &Tensor, shape: Vec<usize>) -> Result<Tensor> {
    let src = x.as_f32()?;
    let inner: usize = x.shape[2..].iter().product();
    let planes = x.shape[0] * x.shape[1];
    let mut out = ctx.alloc(planes);
    for (i, o) in out.iter_mut().enumerate() {
        *o = src[i * inner..(i + 1) * inner].iter().sum::<f32>() / inner as f32;
    }
    Ok(Tensor::f32(shape, out))
}

pub fn resize_shape(x: &[usize], inputs: &[Option<Known>]) -> Result<Vec<usize>> {
    let value = |i: usize| {
        inputs
            .get(i)
            .and_then(|k| k.as_ref())
            .and_then(Known::value)
            .filter(|t| !t.is_empty())
    };
    if let Some(sizes) = value(3) {
        let sizes = super::layout::shape_values(&sizes.to_i64_vec()?)?;
        ensure!(sizes.len() == x.len(), "Resize sizes do not fit the input rank");
        return Ok(sizes);
    }
    let Some(scales) = value(2) else {
        bail!("Resize needs constant scales or sizes")
    };
    let scales = scales.to_f32_vec();
    ensure!(scales.len() == x.len(), "Resize scales do not fit the input rank");
    Ok(x.iter()
        .zip(&scales)
        .map(|(d, s)| (*d as f32 * s).floor() as usize)
        .collect())
}

/// Nearest-neighbour resize with asymmetric coordinates rounded down.
pub fn resize_nearest(ctx: &mut Ctx, x: &Tensor, shape: Vec<usize>) -> Result<Tensor> {
    ensure!(
        x.shape.len() == 4 && shape[..2] == x.shape[..2],
        "Resize supports spatial scaling of NCHW only"
    );
    let src = x.as_f32()?;
    let (h, w, oh, ow) = (x.shape[2], x.shape[3], shape[2], shape[3]);
    let (sy, sx) = (oh as f32 / h as f32, ow as f32 / w as f32);
    let xs: Vec<usize> = (0..ow).map(|o| ((o as f32 / sx).floor() as usize).min(w - 1)).collect();
    let mut out = ctx.alloc(numel(&shape));
    for_each_run(&mut out, oh * ow, &|index, dst| {
        let plane = &src[index * h * w..(index + 1) * h * w];
        for oy in 0..oh {
            let iy = ((oy as f32 / sy).floor() as usize).min(h - 1);
            let line = &plane[iy * w..(iy + 1) * w];
            for (o, ix) in dst[oy * ow..(oy + 1) * ow].iter_mut().zip(&xs) {
                *o = line[*ix];
            }
        }
    });
    Ok(Tensor::f32(shape, out))
}

pub fn batchnorm_params(
    scale: &Tensor,
    bias: &Tensor,
    mean: &Tensor,
    var: &Tensor,
    epsilon: f32,
) -> Result<(Vec<f32>, Vec<f32>)> {
    let (g, b, m, v) = (scale.as_f32()?, bias.as_f32()?, mean.as_f32()?, var.as_f32()?);
    ensure!(
        g.len() == b.len() && b.len() == m.len() && m.len() == v.len(),
        "BatchNormalization parameters differ in length"
    );
    let s: Vec<f32> = g.iter().zip(v).map(|(g, v)| g / (v + epsilon).sqrt()).collect();
    let shift = b.iter().zip(m).zip(&s).map(|((b, m), s)| b - m * s).collect();
    Ok((s, shift))
}

/// Normalizes over the axes from `axis` on, then scales and shifts by `gamma` and `beta`.
pub fn layer_norm(
    ctx: &mut Ctx,
    x: super::Arg<'_>,
    gamma: &Tensor,
    beta: Option<&Tensor>,
    axis_attr: i64,
    epsilon: f32,
) -> Result<Tensor> {
    let shape = x.t().shape.clone();
    let a = axis(axis_attr, shape.len())?;
    let inner: usize = shape[a..].iter().product();
    let g = gamma.as_f32()?;
    let b = beta.map(Tensor::as_f32).transpose()?;
    ensure!(
        g.len() == inner && b.is_none_or(|b| b.len() == inner),
        "LayerNorm parameters do not fit {shape:?}"
    );
    let mut data = match x.take_f32() {
        Ok((_, v)) => v,
        Err(x) => {
            let mut out = ctx.alloc(x.t().len());
            out.copy_from_slice(x.t().as_f32()?);
            out
        }
    };
    for_each_run(&mut data, inner, &|_, row| layer_norm_row(row, g, b, epsilon));
    Ok(Tensor::f32(shape, data))
}

#[inline]
fn lane_sum(values: &[f32], f: impl Fn(f32) -> f32) -> f32 {
    let mut lanes = [0f32; 8];
    let (chunks, tail) = values.as_chunks::<8>();
    for c in chunks {
        for i in 0..8 {
            lanes[i] += f(c[i]);
        }
    }
    let mut s = ((lanes[0] + lanes[4]) + (lanes[1] + lanes[5])) + ((lanes[2] + lanes[6]) + (lanes[3] + lanes[7]));
    for v in tail {
        s += f(*v);
    }
    s
}

pub fn layer_norm_row(row: &mut [f32], g: &[f32], b: Option<&[f32]>, epsilon: f32) {
    let n = row.len() as f32;
    let mean = lane_sum(row, |v| v) / n;
    let var = lane_sum(row, |v| (v - mean) * (v - mean)) / n;
    let denom = (var + epsilon).sqrt();
    match b {
        Some(b) => {
            for ((v, g), b) in row.iter_mut().zip(g).zip(b) {
                *v = ((*v - mean) / denom) * g + b;
            }
        }
        None => {
            for (v, g) in row.iter_mut().zip(g) {
                *v = ((*v - mean) / denom) * g;
            }
        }
    }
}

pub fn softmax(ctx: &mut Ctx, x: super::Arg<'_>, axis_attr: i64, legacy: bool) -> Result<Tensor> {
    let shape = x.t().shape.clone();
    let a = axis(axis_attr, shape.len())?;
    let (len, after) = if legacy {
        (shape[a..].iter().product(), 1)
    } else {
        (shape[a], shape[a + 1..].iter().product::<usize>())
    };
    let mut data = match x.take_f32() {
        Ok((_, v)) => v,
        Err(x) => {
            let mut out = ctx.alloc(x.t().len());
            out.copy_from_slice(x.t().as_f32()?);
            out
        }
    };
    if after == 1 {
        for_each_run(&mut data, len.max(1), &|_, row| softmax_row(row));
    } else {
        for_each_run(&mut data, len * after, &|_, block| {
            for j in 0..after {
                let mut max = f32::NEG_INFINITY;
                for i in 0..len {
                    max = max.max(block[i * after + j]);
                }
                let mut sum = 0f32;
                for i in 0..len {
                    let e = math::exp(block[i * after + j] - max);
                    block[i * after + j] = e;
                    sum += e;
                }
                for i in 0..len {
                    block[i * after + j] /= sum;
                }
            }
        });
    }
    Ok(Tensor::f32(shape, data))
}

pub fn softmax_row(row: &mut [f32]) {
    let mut highs = [f32::NEG_INFINITY; 8];
    let (chunks, tail) = row.as_chunks::<8>();
    for c in chunks {
        for i in 0..8 {
            highs[i] = highs[i].max(c[i]);
        }
    }
    let max = tail
        .iter()
        .fold(highs.iter().fold(f32::NEG_INFINITY, |m, v| m.max(*v)), |m, v| m.max(*v));
    let mut lanes = [0f32; 8];
    let (chunks, tail) = row.as_chunks_mut::<8>();
    for c in chunks {
        for i in 0..8 {
            c[i] = math::exp(c[i] - max);
            lanes[i] += c[i];
        }
    }
    let mut sum = ((lanes[0] + lanes[4]) + (lanes[1] + lanes[5])) + ((lanes[2] + lanes[6]) + (lanes[3] + lanes[7]));
    for v in tail {
        *v = math::exp(*v - max);
        sum += *v;
    }
    for v in row.iter_mut() {
        *v /= sum;
    }
}

pub fn reduce_axes(
    attr: Option<&[i64]>,
    input: Option<&Known>,
    rank: usize,
    noop_with_empty: bool,
) -> Result<Vec<usize>> {
    let axes = match (attr, input) {
        (Some(a), _) => a.to_vec(),
        (None, Some(k)) => match k.value() {
            Some(t) => t.to_i64_vec()?,
            None => bail!("Reduce axes must be known before running"),
        },
        (None, None) => Vec::new(),
    };
    if axes.is_empty() {
        return Ok(if noop_with_empty {
            Vec::new()
        } else {
            (0..rank).collect()
        });
    }
    let mut out: Vec<usize> = axes.iter().map(|a| axis(*a, rank)).collect::<Result<_>>()?;
    out.sort_unstable();
    out.dedup();
    Ok(out)
}

pub fn reduce_shape(x: &[usize], axes: &[usize], keepdims: bool) -> Vec<usize> {
    x.iter()
        .enumerate()
        .filter_map(|(i, d)| {
            if axes.contains(&i) {
                keepdims.then_some(1)
            } else {
                Some(*d)
            }
        })
        .collect()
}

pub fn reduce(ctx: &mut Ctx, x: &Tensor, kind: &ReduceKind, axes: &[usize], keepdims: bool) -> Result<Tensor> {
    let shape = reduce_shape(&x.shape, axes, keepdims);
    let src = x.as_f32()?;
    let rank = x.shape.len();
    let count: usize = axes.iter().map(|a| x.shape[*a]).product();
    let finish = |s: f32| match kind {
        ReduceKind::Mean => s / count as f32,
        ReduceKind::Sum => s,
        ReduceKind::L2 => s.sqrt(),
    };
    let square = matches!(kind, ReduceKind::L2);
    let mut out = ctx.alloc(numel(&shape));
    let trailing = axes.iter().enumerate().all(|(i, a)| *a == rank - axes.len() + i);
    if trailing && count > 0 {
        for (o, row) in out.iter_mut().zip(src.chunks_exact(count)) {
            *o = finish(if square {
                lane_sum(row, |v| v * v)
            } else {
                lane_sum(row, |v| v)
            });
        }
    } else {
        out.fill(0.0);
        let mut strides = vec![1usize; rank];
        for i in (0..rank.saturating_sub(1)).rev() {
            strides[i] = strides[i + 1] * x.shape[i + 1];
        }
        let kept: Vec<usize> = (0..rank).filter(|a| !axes.contains(a)).collect();
        let mut out_strides = vec![1usize; kept.len()];
        for i in (0..kept.len().saturating_sub(1)).rev() {
            out_strides[i] = out_strides[i + 1] * x.shape[kept[i + 1]];
        }
        for (flat, v) in src.iter().enumerate() {
            let mut o = 0;
            for (j, &a) in kept.iter().enumerate() {
                o += (flat / strides[a] % x.shape[a]) * out_strides[j];
            }
            out[o] += if square { v * v } else { *v };
        }
        out.iter_mut().for_each(|v| *v = finish(*v));
    }
    Ok(Tensor::f32(shape, out))
}

pub fn argmax(x: &Tensor, axis_attr: i64, select_last: bool, shape: Vec<usize>) -> Result<Tensor> {
    let a = axis(axis_attr, x.shape.len())?;
    let len = x.shape[a];
    ensure!(len > 0, "ArgMax over an empty axis");
    let outer: usize = x.shape[..a].iter().product();
    let inner: usize = x.shape[a + 1..].iter().product();
    let values = x.to_f32_vec();
    let mut out = Vec::with_capacity(outer * inner);
    for o in 0..outer {
        for i in 0..inner {
            let mut best = 0;
            for j in 1..len {
                let (v, b) = (values[(o * len + j) * inner + i], values[(o * len + best) * inner + i]);
                if v > b || (select_last && v == b) {
                    best = j;
                }
            }
            out.push(best as i64);
        }
    }
    Ok(Tensor::i64(shape, out))
}

/// `Σ_d a[t, d] · table[t, d, :]`: an element-wise product with a constant table followed by a sum
/// over one axis, without materializing the product.
#[derive(Debug)]
pub struct WeightedSum {
    pub t: usize,
    pub d: usize,
    pub e: usize,
    /// `t·d·e` values, f32 or half-precision.
    pub table: crate::tensor::Data,
}

impl WeightedSum {
    pub fn output_shape(&self, a: &[usize]) -> Result<Vec<usize>> {
        let r = a.len();
        ensure!(
            r >= 3 && a[r - 3] == self.t && a[r - 2] == self.d && a[r - 1] == 1,
            "weighted sum input {a:?} does not fit its table"
        );
        ensure!(
            a[..r - 3].iter().all(|d| *d == 1),
            "weighted sum input {a:?} has a batch"
        );
        let mut out = a[..r - 3].to_vec();
        out.extend([self.t, self.e]);
        Ok(out)
    }

    pub fn run(&self, ctx: &mut Ctx, a: &Tensor, shape: Vec<usize>) -> Result<Tensor> {
        let w = a.as_f32()?;
        let (d, e) = (self.d, self.e);
        let mut out = ctx.alloc(self.t * e);
        let accumulate = |row: &mut [f32], s: f32, line: &[f32]| {
            for (o, v) in row.iter_mut().zip(line) {
                *o += s * v;
            }
        };
        match &self.table {
            crate::tensor::Data::F32(table) => for_each_run(&mut out, e, &|t, row| {
                row.fill(0.0);
                for k in 0..d {
                    accumulate(row, w[t * d + k], &table[(t * d + k) * e..(t * d + k + 1) * e]);
                }
            }),
            crate::tensor::Data::F16(table) => for_each_run(&mut out, e, &|t, row| {
                row.fill(0.0);
                let mut line = vec![0f32; e];
                for k in 0..d {
                    crate::tensor::widen_f16(&table[(t * d + k) * e..(t * d + k + 1) * e], &mut line);
                    accumulate(row, w[t * d + k], &line);
                }
            }),
            _ => bail!("weighted sum table must be floating point"),
        }
        Ok(Tensor::f32(shape, out))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ops::ConvAttrs;

    fn naive_conv(x: &[f32], xs: [usize; 4], w: &[f32], ws: [usize; 4], a: &ConvAttrs, out: [usize; 4]) -> Vec<f32> {
        let g = a.group;
        let (cig, cog) = (ws[1], ws[0] / g);
        let mut y = vec![0f32; out.iter().product()];
        for n in 0..out[0] {
            for o in 0..out[1] {
                let gi = o / cog;
                for oy in 0..out[2] {
                    for ox in 0..out[3] {
                        let mut s = 0f64;
                        for c in 0..cig {
                            for ky in 0..ws[2] {
                                for kx in 0..ws[3] {
                                    let iy = (oy * a.strides[0] + ky * a.dilations[0]) as i64 - a.pads[0] as i64;
                                    let ix = (ox * a.strides[1] + kx * a.dilations[1]) as i64 - a.pads[1] as i64;
                                    if iy < 0 || ix < 0 || iy >= xs[2] as i64 || ix >= xs[3] as i64 {
                                        continue;
                                    }
                                    let xv =
                                        x[((n * xs[1] + gi * cig + c) * xs[2] + iy as usize) * xs[3] + ix as usize];
                                    let wv = w[((o * cig + c) * ws[2] + ky) * ws[3] + kx];
                                    s += f64::from(xv) * f64::from(wv);
                                }
                            }
                        }
                        y[((n * out[1] + o) * out[2] + oy) * out[3] + ox] = s as f32;
                    }
                }
            }
        }
        y
    }

    #[test]
    fn convolutions_match_a_naive_loop() {
        let mut ctx = Ctx::default();
        type Case = ([usize; 4], [usize; 4], usize, [usize; 2], [usize; 4], [usize; 2]);
        let cases: &[Case] = &[
            ([1, 3, 9, 11], [8, 3, 3, 3], 1, [1, 1], [1, 1, 1, 1], [1, 1]),
            ([2, 4, 8, 8], [6, 2, 3, 3], 2, [2, 2], [0, 0, 1, 1], [1, 1]),
            ([1, 5, 7, 7], [5, 1, 3, 3], 5, [1, 1], [1, 1, 1, 1], [1, 1]),
            ([1, 5, 9, 8], [5, 1, 3, 3], 5, [2, 2], [1, 1, 1, 1], [1, 1]),
            ([1, 4, 6, 6], [7, 4, 1, 1], 1, [1, 1], [0, 0, 0, 0], [1, 1]),
            ([1, 3, 16, 16], [4, 3, 4, 4], 1, [4, 4], [0, 0, 0, 0], [1, 1]),
            ([1, 2, 9, 9], [3, 2, 3, 3], 1, [1, 1], [2, 2, 2, 2], [2, 2]),
            ([1, 5, 9, 9], [40, 5, 3, 3], 1, [1, 1], [1, 1, 1, 1], [1, 1]),
            ([1, 3, 6, 21], [3, 1, 3, 3], 3, [1, 1], [1, 1, 1, 1], [1, 1]),
            ([2, 4, 9, 30], [4, 1, 3, 3], 4, [1, 1], [2, 2, 2, 2], [2, 2]),
            ([1, 2, 5, 19], [2, 1, 5, 5], 2, [1, 1], [0, 2, 1, 0], [1, 1]),
            ([1, 24, 7, 7], [70, 24, 1, 1], 1, [1, 1], [0, 0, 0, 0], [1, 1]),
            ([1, 3, 64, 70], [16, 3, 3, 3], 1, [2, 2], [1, 1, 1, 1], [1, 1]),
            ([1, 3, 31, 29], [5, 3, 3, 3], 1, [3, 2], [1, 0, 2, 1], [1, 1]),
            ([1, 16, 33, 37], [20, 16, 1, 1], 1, [1, 1], [0, 0, 0, 0], [1, 1]),
            ([1, 32, 40, 41], [64, 32, 1, 1], 1, [1, 1], [0, 0, 0, 0], [1, 1]),
            ([1, 64, 12, 13], [128, 64, 3, 3], 1, [1, 1], [1, 1, 1, 1], [1, 1]),
            ([1, 8, 20, 20], [8, 4, 3, 3], 2, [1, 1], [1, 1, 1, 1], [1, 1]),
            ([1, 4, 10, 9], [4, 1, 3, 3], 4, [1, 1], [0, 0, 1, 1], [1, 1]),
            ([1, 2, 1, 2], [2, 1, 3, 3], 2, [1, 1], [1, 1, 1, 1], [1, 1]),
            ([1, 3, 5, 1], [3, 1, 3, 3], 3, [1, 1], [1, 1, 1, 1], [1, 1]),
            ([1, 3, 6, 6], [3, 1, 3, 3], 3, [1, 1], [1, 0, 1, 2], [1, 1]),
        ];
        for (i, &(xs, ws, group, strides, pads, dilations)) in cases.iter().enumerate() {
            let x: Vec<f32> = (0..xs.iter().product::<usize>())
                .map(|v| ((v * 7 % 13) as f32 - 6.0) / 6.0)
                .collect();
            let w: Vec<f32> = (0..ws.iter().product::<usize>())
                .map(|v| ((v * 5 % 11) as f32 - 5.0) / 5.0)
                .collect();
            let attrs = ConvAttrs {
                kernel: vec![ws[2], ws[3]],
                strides: strides.to_vec(),
                dilations: dilations.to_vec(),
                pads: pads.to_vec(),
                group,
            };
            let conv = ConvWeights::packed(
                attrs.clone(),
                &Tensor::f32(ws.to_vec(), w.clone()),
                None,
                FusedAct::None,
            )
            .unwrap();
            let shape = conv.output_shape(&xs, None).unwrap();
            let input = Tensor::f32(xs.to_vec(), x.clone());
            let got = conv.run(&mut ctx, &input, None, None, None, shape.clone()).unwrap();
            let want = naive_conv(&x, xs, &w, ws, &attrs, shape.clone().try_into().unwrap());
            for (g, w) in got.as_f32().unwrap().iter().zip(&want) {
                assert!((g - w).abs() < 1e-4, "case {i}: {g} vs {w}");
            }
            if group > 1 || (ws[0], ws[1]) == (1, 1) {
                continue;
            }
            let bias: Vec<f32> = (0..ws[0]).map(|c| c as f32 * 0.25 - 1.0).collect();
            let conv = ConvWeights::packed(
                attrs.clone(),
                &Tensor::f32(ws.to_vec(), w.clone()),
                Some(bias.clone()),
                FusedAct::Relu,
            )
            .unwrap();
            let z: Vec<f32> = (0..want.len()).map(|v| ((v * 3 % 17) as f32 - 8.0) / 4.0).collect();
            let plane = shape[2] * shape[3];
            for residual in [
                Arg::Ref(&Tensor::f32(shape.clone(), z.clone())),
                Arg::Own(Tensor::f32(shape.clone(), z.clone())),
            ] {
                let got = conv
                    .run(&mut ctx, &input, None, None, Some(residual), shape.clone())
                    .unwrap();
                for (j, g) in got.as_f32().unwrap().iter().enumerate() {
                    let w = (want[j] + z[j] + bias[j / plane % ws[0]]).max(0.0);
                    assert!((g - w).abs() < 1e-4, "case {i} with a residual: {g} vs {w}");
                }
            }
        }
    }

    #[test]
    fn softmax_and_layer_norm_rows_are_normalized() {
        let mut row = [1.0f32, 2.0, 3.0, -1e9];
        softmax_row(&mut row);
        assert!((row.iter().sum::<f32>() - 1.0).abs() < 1e-6 && row[3] == 0.0);
        let mut x = [1.0f32, 2.0, 3.0, 4.0, 5.0];
        layer_norm_row(&mut x, &[1.0; 5], Some(&[0.5; 5]), 0.0);
        assert!((x.iter().sum::<f32>() - 2.5).abs() < 1e-5);
    }

    #[test]
    fn a_fused_residual_broadcasts_like_the_add_it_replaces() {
        let attrs = ConvAttrs {
            kernel: vec![1, 1],
            strides: vec![1, 1],
            dilations: vec![1, 1],
            pads: vec![0; 4],
            group: 1,
        };
        let w = Tensor::f32(vec![3, 2, 1, 1], vec![1.0, 2.0, -1.0, 0.5, 0.0, 3.0]);
        let mut conv = ConvWeights::packed(attrs, &w, Some(vec![0.5, -0.5, 1.0]), FusedAct::Relu).unwrap();
        conv.residual = true;
        let op = crate::ops::Op::Conv(std::sync::Arc::new(conv));
        let x = Tensor::f32(vec![1, 2, 1, 2], vec![1.0, -2.0, 0.5, 4.0]);
        let z = Tensor::f32(vec![1, 3, 1, 1], vec![-1.0, 2.0, -20.0]);
        let mut ctx = Ctx::default();
        ctx.recycle(Tensor::f32(vec![1024], vec![7.0; 1024]));
        let out = [(crate::tensor::DType::F32, vec![1, 3, 1, 2])];
        let y = op
            .run(&mut ctx, vec![Some(Arg::Ref(&x)), Some(Arg::Ref(&z))], &out)
            .unwrap();
        let want: Vec<f32> = [[2.0, 6.0], [-0.75, 4.0], [1.5, 12.0]]
            .iter()
            .zip([(-1.0, 0.5), (2.0, -0.5), (-20.0, 1.0)])
            .flat_map(|(row, (z, b))| row.map(|v: f32| (v + z + b).max(0.0)))
            .collect();
        assert_eq!(y[0].as_f32().unwrap(), &want[..]);
    }

    #[test]
    fn batched_matmul_broadcasts_its_batch() {
        let mut ctx = Ctx::default();
        let a = Tensor::f32(vec![2, 1, 2, 3], (0..12).map(|v| v as f32).collect());
        let b = Tensor::f32(vec![3, 3, 1], (0..9).map(|v| v as f32).collect());
        let shape = matmul_shape(&a.shape, &b.shape).unwrap();
        assert_eq!(shape, [2, 3, 2, 1]);
        let y = matmul(&mut ctx, &a, &b, &shape).unwrap();
        let y = y.as_f32().unwrap();
        assert_eq!(y[0], 0.0 * 0.0 + 1.0 * 1.0 + 2.0 * 2.0);
        assert_eq!(y[11], 9.0 * 6.0 + 10.0 * 7.0 + 11.0 * 8.0);
    }

    #[test]
    fn halving_max_pool_matches_the_general_window_loop() {
        let mut ctx = Ctx::default();
        for (h, w) in [(4, 4), (7, 9), (2, 3), (33, 18)] {
            let x: Vec<f32> = (0..2 * 3 * h * w)
                .map(|v| ((v * 37 % 101) as f32 - 50.0) / 7.0)
                .collect();
            let x = Tensor::f32(vec![2, 3, h, w], x);
            let attrs = |kernel: usize| ConvAttrs {
                kernel: vec![kernel, kernel],
                strides: vec![2, 2],
                dilations: vec![1, 1],
                pads: vec![0, 0, 0, 0],
                group: 1,
            };
            let shape = pool_shape(&x.shape, &attrs(2), false).unwrap();
            let got = max_pool(&mut ctx, &x, &attrs(2), shape.clone()).unwrap();
            let src = x.as_f32().unwrap();
            let want: Vec<f32> = (0..numel(&shape))
                .map(|i| {
                    let (plane, oy, ox) = (i / (shape[2] * shape[3]), i / shape[3] % shape[2], i % shape[3]);
                    let at = |y: usize, x: usize| src[plane * h * w + y * w + x];
                    at(2 * oy, 2 * ox)
                        .max(at(2 * oy, 2 * ox + 1))
                        .max(at(2 * oy + 1, 2 * ox))
                        .max(at(2 * oy + 1, 2 * ox + 1))
                })
                .collect();
            assert_eq!(got.as_f32().unwrap(), &want[..], "{h}x{w}");
        }
    }
}
