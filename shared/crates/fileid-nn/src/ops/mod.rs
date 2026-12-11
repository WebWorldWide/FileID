//! Operators: parsing from ONNX nodes, shape inference with constant values where an operator
//! needs them (reshape targets, slice bounds, ...), and execution.

pub mod broadcast;
mod elementwise;
mod layout;
mod nn;

use std::sync::Arc;

use crate::error::{Result, bail, ensure};
use crate::arena::{Layout, Replay, Slots};
use crate::onnx;
use crate::tensor::{DType, Data, Tensor};

pub use elementwise::{Bin, Un};
pub use layout::shape_range as layout_shape_range;
pub use nn::{ConvWeights, FusedAct, LinearWeights, WeightedSum, batchnorm_params};

/// What planning knows about a value: its constant contents, or its type and shape.
#[derive(Debug, Clone)]
pub enum Known {
    Const(Arc<Tensor>),
    Meta(DType, Vec<usize>),
}

impl Known {
    pub fn dtype(&self) -> DType {
        match self {
            Known::Const(t) => t.dtype(),
            Known::Meta(d, _) => *d,
        }
    }

    pub fn shape(&self) -> &[usize] {
        match self {
            Known::Const(t) => &t.shape,
            Known::Meta(_, s) => s,
        }
    }

    pub fn value(&self) -> Option<&Tensor> {
        match self {
            Known::Const(t) => Some(t),
            Known::Meta(..) => None,
        }
    }
}

/// Where a step's output buffer comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    /// A new buffer from the session.
    Alloc,
    /// The buffer of the owned input at this index, written in place.
    Reuse(usize),
    /// Not a session buffer: a copy, a constant, or an integer or boolean result.
    Elsewhere,
}

/// An operator input at run time: borrowed, or owned when this is its last reader so the operator
/// may reuse its buffer.
pub enum Arg<'a> {
    Ref(&'a Tensor),
    Own(Tensor),
}

impl Arg<'_> {
    pub fn t(&self) -> &Tensor {
        match self {
            Arg::Ref(t) => t,
            Arg::Own(t) => t,
        }
    }

    pub fn into_owned(self) -> Tensor {
        match self {
            Arg::Ref(t) => t.clone(),
            Arg::Own(t) => t,
        }
    }

    /// The f32 buffer, if this argument is owned f32 data that can be overwritten in place.
    pub fn take_f32(self) -> std::result::Result<(Vec<usize>, Vec<f32>), Self> {
        match self {
            Arg::Own(Tensor {
                shape,
                data: Data::F32(v),
            }) => Ok((shape, v)),
            other => Err(other),
        }
    }
}

/// Per-session scratch. A run that follows its plan's [`Layout`] takes every buffer from the
/// session's slots; a run without one (folding constants, or a plan whose requests could not be
/// foreseen) reuses buffers of dead values from a free list.
#[derive(Default)]
pub struct Ctx {
    free: Vec<Vec<f32>>,
    slots: Slots,
    replay: Option<Replay>,
}

impl Ctx {
    /// A buffer of `len` floats whose contents are unspecified (left over from an earlier value).
    pub fn alloc(&mut self, len: usize) -> Vec<f32> {
        if let Some(replay) = self.replay.as_mut().filter(|r| !r.diverged) {
            if let Some(buffer) = self.slots.take(replay, len) {
                return buffer;
            }
            replay.diverged = true;
        }
        let best = self
            .free
            .iter()
            .enumerate()
            .filter(|(_, v)| v.capacity() >= len)
            .min_by_key(|(_, v)| v.capacity())
            .map(|(i, _)| i);
        match best {
            Some(i) => {
                let mut v = self.free.swap_remove(i);
                if v.len() >= len {
                    v.truncate(len);
                } else {
                    v.resize(len, 0.0);
                }
                v
            }
            None => vec![0.0; len],
        }
    }

    /// Returns a scratch buffer for later `alloc`s.
    pub fn give_back(&mut self, buffer: Vec<f32>) {
        let Some(buffer) = self.slots.put(buffer) else {
            return;
        };
        // A run following a layout keeps only its slots; anything else it is handed (its inputs)
        // goes back to the allocator.
        if buffer.capacity() >= 1024 && self.replay.as_ref().is_none_or(|r| r.diverged) {
            self.free.push(buffer);
        }
    }

    /// Recycles the argument's buffer if it is owned.
    pub fn reclaim(&mut self, arg: Arg<'_>) {
        if let Arg::Own(t) = arg {
            self.recycle(t);
        }
    }

    pub fn recycle(&mut self, tensor: Tensor) {
        if let Data::F32(v) = tensor.data {
            self.give_back(v);
        }
    }

    /// Starts a run that follows `layout`, or one that uses the free list.
    pub fn begin(&mut self, layout: Option<Arc<Layout>>) {
        self.replay = None;
        match layout {
            Some(layout) => {
                self.slots.fit(&layout, &mut self.free);
                self.free.clear();
                self.replay = Some(Replay {
                    layout,
                    next: 0,
                    diverged: false,
                });
            }
            None => self.slots.release(&mut self.free),
        }
    }

    /// Ends a run; true when a run that followed a layout had to leave it.
    pub fn end(&mut self) -> bool {
        let diverged = self.replay.take().is_some_and(|r| r.diverged);
        if diverged {
            self.free.clear();
        }
        diverged
    }
}

#[derive(Debug, Clone)]
pub enum ReduceKind {
    Mean,
    Sum,
    L2,
}

#[derive(Debug, Clone)]
pub struct ConvAttrs {
    pub kernel: Vec<usize>,
    pub strides: Vec<usize>,
    pub dilations: Vec<usize>,
    /// Begin pads then end pads, one per spatial axis.
    pub pads: Vec<usize>,
    pub group: usize,
}

#[derive(Debug, Clone)]
pub enum Op {
    Identity,
    Unary(Un),
    Binary(Bin),
    Where,
    Cast(DType),
    PRelu,
    /// Per-channel `x · scale + shift` along axis 1 (folded BatchNormalization).
    Affine(Arc<(Vec<f32>, Vec<f32>)>),
    BatchNorm {
        epsilon: f32,
    },
    MatMul,
    Gemm {
        alpha: f32,
        beta: f32,
        trans_a: bool,
        trans_b: bool,
    },
    Linear(Arc<LinearWeights>),
    Conv(Arc<ConvWeights>),
    MaxPool {
        attrs: ConvAttrs,
        ceil: bool,
    },
    GlobalAveragePool,
    Resize,
    Pad,
    LayerNorm {
        axis: i64,
        epsilon: f32,
    },
    Softmax {
        axis: i64,
        legacy: bool,
    },
    Reduce {
        kind: ReduceKind,
        axes: Option<Vec<i64>>,
        keepdims: bool,
        noop_with_empty_axes: bool,
    },
    ArgMax {
        axis: i64,
        keepdims: bool,
        select_last: bool,
    },
    Transpose {
        perm: Option<Vec<usize>>,
    },
    Reshape {
        allowzero: bool,
    },
    Flatten {
        axis: i64,
    },
    Squeeze {
        axes: Option<Vec<i64>>,
    },
    Unsqueeze {
        axes: Option<Vec<i64>>,
    },
    Concat {
        axis: i64,
    },
    Slice {
        attrs: Option<layout::SliceAttrs>,
    },
    Gather {
        axis: i64,
    },
    Expand,
    Shape {
        start: i64,
        end: Option<i64>,
    },
    ConstantOfShape(Arc<Tensor>),
    Range,
    WeightedSum(Arc<WeightedSum>),
}

fn dtype_of(onnx_type: i64) -> Result<DType> {
    Ok(match onnx_type {
        onnx::FLOAT | onnx::FLOAT16 | onnx::BFLOAT16 | onnx::DOUBLE => DType::F32,
        onnx::BOOL => DType::Bool,
        onnx::INT8
        | onnx::INT16
        | onnx::INT32
        | onnx::INT64
        | onnx::UINT8
        | onnx::UINT16
        | onnx::UINT32
        | onnx::UINT64 => DType::I64,
        other => bail!("element type {other} is not supported"),
    })
}

pub fn dtype_from_onnx(onnx_type: i64) -> Result<DType> {
    dtype_of(onnx_type)
}

fn usize_list(values: Vec<i64>, what: &str) -> Result<Vec<usize>> {
    values
        .into_iter()
        .map(|v| usize::try_from(v).map_err(|_| crate::Error::new(format!("negative {what}"))))
        .collect()
}

fn conv_attrs(node: &onnx::Node, spatial: Option<usize>) -> Result<ConvAttrs> {
    if let Some(pad) = node.string("auto_pad")? {
        ensure!(
            pad == "NOTSET" || pad == "VALID" && node.attr("pads").is_none(),
            "{}: auto_pad {pad} is not supported",
            node.op_type
        );
    }
    let kernel = usize_list(node.ints("kernel_shape")?.unwrap_or_default(), "kernel size")?;
    let rank = spatial.unwrap_or(kernel.len());
    ensure!(
        rank > 0 && (kernel.is_empty() || kernel.len() == rank),
        "{}: bad kernel_shape",
        node.op_type
    );
    let strides = usize_list(node.ints("strides")?.unwrap_or_else(|| vec![1; rank]), "stride")?;
    let dilations = usize_list(node.ints("dilations")?.unwrap_or_else(|| vec![1; rank]), "dilation")?;
    let pads = usize_list(node.ints("pads")?.unwrap_or_else(|| vec![0; 2 * rank]), "pad")?;
    ensure!(
        strides.len() == rank && dilations.len() == rank && pads.len() == 2 * rank,
        "{}: attribute ranks disagree",
        node.op_type
    );
    ensure!(
        strides.iter().chain(&dilations).all(|v| *v > 0),
        "{}: zero stride or dilation",
        node.op_type
    );
    let group = usize::try_from(node.int("group", 1)?).unwrap_or(0);
    ensure!(group > 0, "{}: bad group", node.op_type);
    Ok(ConvAttrs {
        kernel,
        strides,
        dilations,
        pads,
        group,
    })
}

impl Op {
    /// The operator for an ONNX node, or an error naming what is not supported.
    pub fn parse(node: &onnx::Node, opset: i64) -> Result<Op> {
        ensure!(
            node.domain.is_empty() || node.domain == "ai.onnx",
            "operator {}:{} is not supported",
            node.domain,
            node.op_type
        );
        let op = match node.op_type.as_str() {
            "Identity" | "Dropout" => Op::Identity,
            "Relu" => Op::Unary(Un::Relu),
            "Sigmoid" => Op::Unary(Un::Sigmoid),
            "Erf" => Op::Unary(Un::Erf),
            "Exp" => Op::Unary(Un::Exp),
            "Sqrt" => Op::Unary(Un::Sqrt),
            "Neg" => Op::Unary(Un::Neg),
            "Tanh" => Op::Unary(Un::Tanh),
            "Reciprocal" => Op::Unary(Un::Reciprocal),
            "Add" => Op::Binary(Bin::Add),
            "Sub" => Op::Binary(Bin::Sub),
            "Mul" => Op::Binary(Bin::Mul),
            "Div" => Op::Binary(Bin::Div),
            "Pow" => Op::Binary(Bin::Pow),
            "Equal" => Op::Binary(Bin::Equal),
            "Less" => Op::Binary(Bin::Less),
            "Greater" => Op::Binary(Bin::Greater),
            "Where" => Op::Where,
            "Cast" => Op::Cast(dtype_of(node.int("to", 0)?)?),
            "PRelu" => Op::PRelu,
            "BatchNormalization" => {
                ensure!(
                    node.int("training_mode", 0)? == 0,
                    "BatchNormalization in training mode is not supported"
                );
                Op::BatchNorm {
                    epsilon: node.float("epsilon", 1e-5)?,
                }
            }
            "MatMul" => Op::MatMul,
            "Gemm" => Op::Gemm {
                alpha: node.float("alpha", 1.0)?,
                beta: node.float("beta", 1.0)?,
                trans_a: node.int("transA", 0)? != 0,
                trans_b: node.int("transB", 0)? != 0,
            },
            "Conv" => Op::Conv(Arc::new(ConvWeights::unpacked(conv_attrs(node, None)?))),
            "MaxPool" => {
                ensure!(
                    node.int("storage_order", 0)? == 0,
                    "MaxPool storage_order is not supported"
                );
                let attrs = conv_attrs(node, None)?;
                ensure!(!attrs.kernel.is_empty(), "MaxPool needs kernel_shape");
                Op::MaxPool {
                    attrs,
                    ceil: node.int("ceil_mode", 0)? != 0,
                }
            }
            "GlobalAveragePool" => Op::GlobalAveragePool,
            "Resize" => {
                let mode = node.string("mode")?.unwrap_or_else(|| "nearest".into());
                let transform = node
                    .string("coordinate_transformation_mode")?
                    .unwrap_or_else(|| "half_pixel".into());
                let nearest = node
                    .string("nearest_mode")?
                    .unwrap_or_else(|| "round_prefer_floor".into());
                ensure!(
                    mode == "nearest" && transform == "asymmetric" && nearest == "floor",
                    "Resize mode {mode}/{transform}/{nearest} is not supported"
                );
                ensure!(opset >= 11, "Resize before opset 11 is not supported");
                Op::Resize
            }
            "Pad" => {
                let mode = node.string("mode")?.unwrap_or_else(|| "constant".into());
                ensure!(mode == "constant", "Pad mode {mode} is not supported");
                ensure!(opset >= 11, "Pad before opset 11 is not supported");
                Op::Pad
            }
            "LayerNormalization" => Op::LayerNorm {
                axis: node.int("axis", -1)?,
                epsilon: node.float("epsilon", 1e-5)?,
            },
            "Softmax" => {
                let legacy = opset < 13;
                Op::Softmax {
                    axis: node.int("axis", if legacy { 1 } else { -1 })?,
                    legacy,
                }
            }
            "ReduceMean" | "ReduceSum" | "ReduceL2" => Op::Reduce {
                kind: match node.op_type.as_str() {
                    "ReduceMean" => ReduceKind::Mean,
                    "ReduceSum" => ReduceKind::Sum,
                    _ => ReduceKind::L2,
                },
                axes: node.ints("axes")?,
                keepdims: node.int("keepdims", 1)? != 0,
                noop_with_empty_axes: node.int("noop_with_empty_axes", 0)? != 0,
            },
            "ArgMax" => Op::ArgMax {
                axis: node.int("axis", 0)?,
                keepdims: node.int("keepdims", 1)? != 0,
                select_last: node.int("select_last_index", 0)? != 0,
            },
            "Transpose" => Op::Transpose {
                perm: match node.ints("perm")? {
                    Some(p) => Some(usize_list(p, "permutation axis")?),
                    None => None,
                },
            },
            "Reshape" => Op::Reshape {
                allowzero: node.int("allowzero", 0)? != 0,
            },
            "Flatten" => Op::Flatten {
                axis: node.int("axis", 1)?,
            },
            "Squeeze" => Op::Squeeze {
                axes: node.ints("axes")?,
            },
            "Unsqueeze" => Op::Unsqueeze {
                axes: node.ints("axes")?,
            },
            "Concat" => Op::Concat {
                axis: node.int("axis", 0)?,
            },
            "Slice" => Op::Slice {
                attrs: if opset < 10 {
                    let starts = node.ints("starts")?.unwrap_or_default();
                    let ends = node.ints("ends")?.unwrap_or_default();
                    Some((starts, ends, node.ints("axes")?))
                } else {
                    None
                },
            },
            "Gather" => Op::Gather {
                axis: node.int("axis", 0)?,
            },
            "Expand" => Op::Expand,
            "Shape" => Op::Shape {
                start: node.int("start", 0)?,
                end: node.int("end", i64::MAX).ok().filter(|e| *e != i64::MAX),
            },
            "ConstantOfShape" => Op::ConstantOfShape(Arc::new(match node.attr("value") {
                Some(onnx::AttributeValue::Tensor(t)) => t.clone(),
                None => Tensor::scalar_f32(0.0),
                Some(_) => bail!("ConstantOfShape value is not a tensor"),
            })),
            "Range" => Op::Range,
            other => bail!("operator {other} is not supported"),
        };
        let (required, max) = op.arity();
        ensure!(
            node.inputs.len() <= max
                && node.inputs.len() >= required
                && node.inputs[..required].iter().all(|i| !i.is_empty()),
            "{} takes {required} to {max} inputs, got {:?}",
            node.op_type,
            node.inputs
        );
        Ok(op)
    }

    /// Inputs that must be present, and the most the operator takes.
    fn arity(&self) -> (usize, usize) {
        match self {
            Op::Identity => (1, 3),
            Op::Unary(_) | Op::Cast(_) | Op::MaxPool { .. } | Op::GlobalAveragePool | Op::Softmax { .. } => (1, 1),
            Op::ArgMax { .. }
            | Op::Transpose { .. }
            | Op::Flatten { .. }
            | Op::Shape { .. }
            | Op::ConstantOfShape(_) => (1, 1),
            Op::Affine(_) | Op::Linear(_) | Op::WeightedSum(_) => (1, 1),
            Op::Binary(_) | Op::PRelu | Op::MatMul | Op::Reshape { .. } | Op::Gather { .. } | Op::Expand => (2, 2),
            Op::Where | Op::Range => (3, 3),
            Op::BatchNorm { .. } => (5, 5),
            Op::Gemm { .. } | Op::Conv(_) | Op::LayerNorm { .. } => (2, 3),
            Op::Resize | Op::Pad => (1, 4),
            Op::Reduce { .. } | Op::Squeeze { .. } | Op::Unsqueeze { .. } => (1, 2),
            Op::Slice { .. } => (1, 5),
            Op::Concat { .. } => (1, usize::MAX),
        }
    }

    pub fn name(&self) -> &'static str {
        match self {
            Op::Identity => "Identity",
            Op::Unary(_) => "Unary",
            Op::Binary(_) => "Binary",
            Op::Where => "Where",
            Op::Cast(_) => "Cast",
            Op::PRelu => "PRelu",
            Op::Affine(_) => "Affine",
            Op::BatchNorm { .. } => "BatchNormalization",
            Op::MatMul => "MatMul",
            Op::Gemm { .. } => "Gemm",
            Op::Linear(_) => "Linear",
            Op::Conv(_) => "Conv",
            Op::MaxPool { .. } => "MaxPool",
            Op::GlobalAveragePool => "GlobalAveragePool",
            Op::Resize => "Resize",
            Op::Pad => "Pad",
            Op::LayerNorm { .. } => "LayerNorm",
            Op::Softmax { .. } => "Softmax",
            Op::Reduce { .. } => "Reduce",
            Op::ArgMax { .. } => "ArgMax",
            Op::Transpose { .. } => "Transpose",
            Op::Reshape { .. } => "Reshape",
            Op::Flatten { .. } => "Flatten",
            Op::Squeeze { .. } => "Squeeze",
            Op::Unsqueeze { .. } => "Unsqueeze",
            Op::Concat { .. } => "Concat",
            Op::Slice { .. } => "Slice",
            Op::Gather { .. } => "Gather",
            Op::Expand => "Expand",
            Op::Shape { .. } => "Shape",
            Op::ConstantOfShape(_) => "ConstantOfShape",
            Op::Range => "Range",
            Op::WeightedSum(_) => "WeightedSum",
        }
    }

    /// Output types and shapes. Inputs an operator needs the values of (reshape targets, slice
    /// bounds, ...) must be constant by now.
    pub fn infer(&self, inputs: &[Option<Known>]) -> Result<Vec<(DType, Vec<usize>)>> {
        let get = |i: usize| -> Result<&Known> {
            match inputs.get(i) {
                Some(Some(k)) => Ok(k),
                _ => bail!("{}: input {i} is missing", self.name()),
            }
        };
        let value = |i: usize| -> Result<&Tensor> {
            match get(i)?.value() {
                Some(t) => Ok(t),
                None => bail!("{}: input {i} must be known before running", self.name()),
            }
        };
        let x = get(0)?;
        let one = |shape: Vec<usize>| Ok(vec![(x.dtype(), shape)]);
        match self {
            Op::Identity | Op::Unary(_) | Op::Affine(_) | Op::BatchNorm { .. } | Op::PRelu => one(x.shape().to_vec()),
            Op::Binary(op) => {
                let shape = broadcast::shape(x.shape(), get(1)?.shape())?;
                Ok(vec![(op.out_dtype(x.dtype()), shape)])
            }
            Op::Where => {
                let (a, b) = (get(1)?, get(2)?);
                Ok(vec![(
                    a.dtype(),
                    broadcast::shape_n(&[x.shape(), a.shape(), b.shape()])?,
                )])
            }
            Op::Cast(to) => Ok(vec![(*to, x.shape().to_vec())]),
            Op::MatMul => Ok(vec![(DType::F32, nn::matmul_shape(x.shape(), get(1)?.shape())?)]),
            Op::Gemm { trans_a, trans_b, .. } => {
                let (a, b) = (x.shape(), get(1)?.shape());
                ensure!(a.len() == 2 && b.len() == 2, "Gemm operands must be matrices");
                let (m, ka) = if *trans_a { (a[1], a[0]) } else { (a[0], a[1]) };
                let (kb, n) = if *trans_b { (b[1], b[0]) } else { (b[0], b[1]) };
                ensure!(ka == kb, "Gemm depths {ka} and {kb} differ");
                Ok(vec![(DType::F32, vec![m, n])])
            }
            Op::Linear(w) => {
                let s = x.shape();
                ensure!(s.last() == Some(&w.k), "Linear expects inner size {}, got {s:?}", w.k);
                let mut out = s.to_vec();
                *out.last_mut().unwrap() = w.n;
                Ok(vec![(DType::F32, out)])
            }
            Op::Conv(w) if w.residual => {
                let shape = w.output_shape(x.shape(), None)?;
                let z = get(1)?.shape();
                ensure!(
                    broadcast::shape(&shape, z)? == shape,
                    "Conv residual {z:?} does not broadcast to its output {shape:?}"
                );
                Ok(vec![(DType::F32, shape)])
            }
            Op::Conv(w) => Ok(vec![(
                DType::F32,
                w.output_shape(x.shape(), get(1).ok().map(Known::shape))?,
            )]),
            Op::MaxPool { attrs, ceil } => Ok(vec![(DType::F32, nn::pool_shape(x.shape(), attrs, *ceil)?)]),
            Op::GlobalAveragePool => {
                let s = x.shape();
                ensure!(s.len() >= 3, "GlobalAveragePool needs a spatial input");
                let mut out = s[..2].to_vec();
                out.extend(std::iter::repeat_n(1, s.len() - 2));
                one(out)
            }
            Op::Resize => one(nn::resize_shape(x.shape(), inputs)?),
            Op::Pad => one(layout::pad_shape(
                x.shape(),
                &value(1)?.to_i64_vec()?,
                inputs.get(3).and_then(|k| k.as_ref()),
            )?),
            Op::LayerNorm { .. } | Op::Softmax { .. } => one(x.shape().to_vec()),
            Op::Reduce {
                axes,
                keepdims,
                noop_with_empty_axes,
                ..
            } => {
                let axes = nn::reduce_axes(
                    axes.as_deref(),
                    inputs.get(1).and_then(|k| k.as_ref()),
                    x.shape().len(),
                    *noop_with_empty_axes,
                )?;
                one(nn::reduce_shape(x.shape(), &axes, *keepdims))
            }
            Op::ArgMax { axis, keepdims, .. } => {
                let axis = layout::axis(*axis, x.shape().len())?;
                let mut s = x.shape().to_vec();
                if *keepdims {
                    s[axis] = 1;
                } else {
                    s.remove(axis);
                }
                Ok(vec![(DType::I64, s)])
            }
            Op::Transpose { perm } => {
                let perm = layout::perm(perm.as_deref(), x.shape().len())?;
                one(perm.iter().map(|&p| x.shape()[p]).collect())
            }
            Op::Reshape { allowzero } => one(layout::reshape_shape(x.shape(), &value(1)?.to_i64_vec()?, *allowzero)?),
            Op::Flatten { axis } => {
                let s = x.shape();
                let axis = if *axis < 0 {
                    layout::axis(*axis, s.len())?
                } else {
                    (*axis as usize).min(s.len())
                };
                one(vec![s[..axis].iter().product(), s[axis..].iter().product()])
            }
            Op::Squeeze { axes } => {
                let axes = match axes {
                    Some(a) => Some(a.clone()),
                    None => inputs
                        .get(1)
                        .and_then(|k| k.as_ref())
                        .map(|k| k.value().map(Tensor::to_i64_vec))
                        .transpose_known()?,
                };
                one(layout::squeeze_shape(x.shape(), axes.as_deref())?)
            }
            Op::Unsqueeze { axes } => {
                let axes = match axes {
                    Some(a) => a.clone(),
                    None => value(1)?.to_i64_vec()?,
                };
                one(layout::unsqueeze_shape(x.shape(), &axes)?)
            }
            Op::Concat { axis } => {
                let shapes: Vec<&[usize]> = inputs.iter().flatten().map(Known::shape).collect();
                one(layout::concat_shape(&shapes, *axis)?)
            }
            Op::Slice { attrs } => {
                let params = layout::slice_params(attrs.as_ref(), inputs, x.shape())?;
                one(params.iter().map(|p| p.len).collect())
            }
            Op::Gather { axis } => {
                let axis = layout::axis(*axis, x.shape().len())?;
                let idx = get(1)?.shape();
                let s = x.shape();
                let mut out = s[..axis].to_vec();
                out.extend_from_slice(idx);
                out.extend_from_slice(&s[axis + 1..]);
                one(out)
            }
            Op::Expand => {
                let target = layout::shape_values(&value(1)?.to_i64_vec()?)?;
                one(broadcast::shape(x.shape(), &target)?)
            }
            Op::Shape { start, end } => {
                let (a, b) = layout::shape_range(x.shape().len(), *start, *end);
                Ok(vec![(DType::I64, vec![b - a])])
            }
            Op::ConstantOfShape(v) => Ok(vec![(v.dtype(), layout::shape_values(&value(0)?.to_i64_vec()?)?)]),
            Op::Range => {
                let t = layout::range(value(0)?, value(1)?, value(2)?)?;
                Ok(vec![(t.dtype(), t.shape.clone())])
            }
            Op::WeightedSum(w) => one(w.output_shape(x.shape())?),
        }
    }

    /// The session buffers [`Self::run`] asks `ctx` for, given each input's type, shape and
    /// value when constant, which inputs it owns, and the pool width: where output 0's buffer
    /// comes from, and the scratch it takes and returns, in order. `None` when that depends on
    /// something only known while running.
    pub fn buffers(
        &self,
        inputs: &[Option<(DType, &[usize], Option<&Tensor>)>],
        own: &[bool],
        out: &[(DType, Vec<usize>)],
        width: usize,
    ) -> Option<(Source, Vec<usize>)> {
        let (dtype, shape, _) = (*inputs.first()?)?;
        let owned = |i: usize| own.get(i).copied().unwrap_or(false);
        let f32_in = dtype == DType::F32;
        let in_place = || {
            if !f32_in {
                Source::Elsewhere
            } else if owned(0) {
                Source::Reuse(0)
            } else {
                Source::Alloc
            }
        };
        let moved = || if owned(0) { Source::Reuse(0) } else { Source::Elsewhere };
        let new_if_f32 = || if f32_in { Source::Alloc } else { Source::Elsewhere };
        let source = match self {
            Op::Identity | Op::Reshape { .. } | Op::Flatten { .. } | Op::Squeeze { .. } | Op::Unsqueeze { .. } => {
                moved()
            }
            Op::Cast(to) if *to == dtype => moved(),
            Op::Cast(_) | Op::Shape { .. } | Op::ConstantOfShape(_) | Op::Range | Op::ArgMax { .. } => {
                Source::Elsewhere
            }
            Op::Unary(_) | Op::PRelu | Op::Affine(_) | Op::BatchNorm { .. } | Op::LayerNorm { .. } | Op::Softmax { .. } => {
                in_place()
            }
            Op::Binary(op) => {
                let (b_dtype, b_shape, b_value) = (*inputs.get(1)?)?;
                if matches!(op, Bin::Equal | Bin::Less | Bin::Greater) || !f32_in || b_dtype != DType::F32 {
                    Source::Elsewhere
                } else if *op == Bin::Pow
                    && crate::tensor::numel(b_shape) == 1
                    && matches!(*b_value?.as_f32().ok()?.first()?, 2.0 | 0.5 | 1.0)
                {
                    // A square, square root or identity runs on `a` in place or on a copy of it.
                    if owned(0) { Source::Reuse(0) } else { Source::Elsewhere }
                } else if shape == out[0].1.as_slice() && owned(0) {
                    Source::Reuse(0)
                } else if b_shape == out[0].1.as_slice() && owned(1) {
                    Source::Reuse(1)
                } else {
                    Source::Alloc
                }
            }
            Op::Where => match inputs.get(1).copied().flatten() {
                Some((DType::F32, ..)) => Source::Alloc,
                _ => Source::Elsewhere,
            },
            Op::Transpose { .. } | Op::Concat { .. } | Op::Slice { .. } | Op::Gather { .. } | Op::Expand => {
                new_if_f32()
            }
            Op::MatMul
            | Op::Gemm { .. }
            | Op::MaxPool { .. }
            | Op::GlobalAveragePool
            | Op::Resize
            | Op::Pad
            | Op::Reduce { .. }
            | Op::WeightedSum(_) => Source::Alloc,
            Op::Linear(w) => return Some((Source::Alloc, w.scratch(crate::tensor::numel(shape)))),
            Op::Conv(w) => {
                let scratch = w.scratch(shape, &out[0].1, width)?;
                if !w.residual {
                    return Some((Source::Alloc, scratch));
                }
                let (z_dtype, z_shape, _) = (*inputs.get(1)?)?;
                if z_shape != out[0].1.as_slice() || z_dtype != DType::F32 {
                    return None;
                }
                let source = if owned(1) { Source::Reuse(1) } else { Source::Elsewhere };
                return Some((source, scratch));
            }
        };
        Some((source, Vec::new()))
    }

    /// Runs the operator. Owned inputs it did not reuse go back to `ctx` for later outputs, so a
    /// session's runs reuse its buffers instead of returning them to the allocator.
    pub fn run(
        &self,
        ctx: &mut Ctx,
        mut args: Vec<Option<Arg<'_>>>,
        out: &[(DType, Vec<usize>)],
    ) -> Result<Vec<Tensor>> {
        let result = self.run_args(ctx, &mut args, out);
        for arg in args.into_iter().flatten() {
            ctx.reclaim(arg);
        }
        result
    }

    fn run_args(
        &self,
        ctx: &mut Ctx,
        args: &mut Vec<Option<Arg<'_>>>,
        out: &[(DType, Vec<usize>)],
    ) -> Result<Vec<Tensor>> {
        let take = |args: &mut Vec<Option<Arg<'_>>>, i: usize| -> Result<()> {
            ensure!(
                args.get(i).is_some_and(Option::is_some),
                "{}: input {i} is missing",
                self.name()
            );
            Ok(())
        };
        take(args, 0)?;
        let shape = || out[0].1.clone();
        let single = |t: Tensor| Ok(vec![t]);
        macro_rules! arg {
            ($i:expr) => {
                match args.get($i) {
                    Some(Some(a)) => a.t(),
                    _ => bail!("{}: input {} is missing", self.name(), $i),
                }
            };
        }
        match self {
            Op::Identity => single(args.swap_remove(0).unwrap().into_owned()),
            Op::Unary(op) => single(elementwise::unary(ctx, *op, args.swap_remove(0).unwrap())?),
            Op::Binary(op) => {
                let b = args.pop().flatten();
                let a = args.pop().flatten();
                match (a, b) {
                    (Some(a), Some(b)) => single(elementwise::binary(ctx, *op, a, b, &out[0].1)?),
                    _ => bail!("{}: missing operand", self.name()),
                }
            }
            Op::Where => single(elementwise::where_(ctx, arg!(0), arg!(1), arg!(2), &shape())?),
            Op::Cast(to) => single(elementwise::cast(args.swap_remove(0).unwrap(), *to)),
            Op::PRelu => {
                let slope = arg!(1).as_f32()?.to_vec();
                let slope_shape = arg!(1).shape.clone();
                single(elementwise::prelu(
                    ctx,
                    args.swap_remove(0).unwrap(),
                    &slope,
                    &slope_shape,
                )?)
            }
            Op::Affine(p) => single(elementwise::affine(ctx, args.swap_remove(0).unwrap(), &p.0, &p.1)?),
            Op::BatchNorm { epsilon } => {
                let (scale, shift) = nn::batchnorm_params(arg!(1), arg!(2), arg!(3), arg!(4), *epsilon)?;
                single(elementwise::affine(ctx, args.swap_remove(0).unwrap(), &scale, &shift)?)
            }
            Op::MatMul => single(nn::matmul(ctx, arg!(0), arg!(1), &shape())?),
            Op::Gemm {
                alpha,
                beta,
                trans_a,
                trans_b,
            } => {
                let c = args.get(2).and_then(|a| a.as_ref()).map(Arg::t);
                single(nn::gemm(
                    ctx,
                    arg!(0),
                    arg!(1),
                    c,
                    (*alpha, *beta),
                    (*trans_a, *trans_b),
                )?)
            }
            Op::Linear(w) => single(w.run(ctx, arg!(0), shape())?),
            Op::Conv(w) if w.residual => {
                take(args, 1)?;
                let mut z = args[1].take();
                if let Some(r) = z.as_ref().filter(|r| r.t().shape != out[0].1) {
                    let mut zeros = ctx.alloc(crate::tensor::numel(&out[0].1));
                    zeros.fill(0.0);
                    let zeros = Tensor::f32(out[0].1.clone(), zeros);
                    let full = elementwise::binary(ctx, Bin::Add, Arg::Own(zeros), Arg::Ref(r.t()), &out[0].1)?;
                    z = Some(Arg::Own(full));
                }
                single(w.run(ctx, arg!(0), None, None, z, shape())?)
            }
            Op::Conv(w) => {
                let weight = args.get(1).and_then(|a| a.as_ref()).map(Arg::t);
                let bias = args.get(2).and_then(|a| a.as_ref()).map(Arg::t);
                single(w.run(ctx, arg!(0), weight, bias, None, shape())?)
            }
            Op::MaxPool { attrs, .. } => single(nn::max_pool(ctx, arg!(0), attrs, shape())?),
            Op::GlobalAveragePool => single(nn::global_average_pool(ctx, arg!(0), shape())?),
            Op::Resize => single(nn::resize_nearest(ctx, arg!(0), shape())?),
            Op::Pad => {
                let value = match args.get(2) {
                    Some(Some(v)) => v.t().to_f32_vec().first().copied().unwrap_or(0.0),
                    _ => 0.0,
                };
                let pads = arg!(1).to_i64_vec()?;
                let axes = args
                    .get(3)
                    .and_then(|a| a.as_ref())
                    .map(|a| a.t().to_i64_vec())
                    .transpose()?;
                single(layout::pad(ctx, arg!(0), &pads, axes.as_deref(), value, shape())?)
            }
            Op::LayerNorm { axis, epsilon } => {
                let mut it = std::mem::take(args).into_iter();
                let x = it
                    .next()
                    .flatten()
                    .ok_or_else(|| crate::Error::new("LayerNorm: input is missing"))?;
                let gamma = it
                    .next()
                    .flatten()
                    .ok_or_else(|| crate::Error::new("LayerNorm: scale is missing"))?;
                let bias = it.next().flatten();
                single(nn::layer_norm(
                    ctx,
                    x,
                    gamma.t(),
                    bias.as_ref().map(Arg::t),
                    *axis,
                    *epsilon,
                )?)
            }
            Op::Softmax { axis, legacy } => single(nn::softmax(ctx, args.swap_remove(0).unwrap(), *axis, *legacy)?),
            Op::Reduce {
                kind,
                axes,
                keepdims,
                noop_with_empty_axes,
            } => {
                let x = arg!(0);
                let given = args
                    .get(1)
                    .and_then(|a| a.as_ref())
                    .map(|a| Known::Const(Arc::new(a.t().clone())));
                let axes = nn::reduce_axes(axes.as_deref(), given.as_ref(), x.shape.len(), *noop_with_empty_axes)?;
                single(nn::reduce(ctx, x, kind, &axes, *keepdims)?)
            }
            Op::ArgMax { axis, select_last, .. } => single(nn::argmax(arg!(0), *axis, *select_last, shape())?),
            Op::Transpose { perm } => {
                let x = arg!(0);
                let perm = layout::perm(perm.as_deref(), x.shape.len())?;
                single(layout::transpose(ctx, x, &perm)?)
            }
            Op::Reshape { .. } | Op::Flatten { .. } | Op::Squeeze { .. } | Op::Unsqueeze { .. } => {
                single(args.swap_remove(0).unwrap().into_owned().reshaped(shape())?)
            }
            Op::Concat { axis } => {
                let parts: Vec<&Tensor> = args.iter().flatten().map(Arg::t).collect();
                single(layout::concat(ctx, &parts, *axis, shape())?)
            }
            Op::Slice { attrs } => {
                let known: Vec<Option<Known>> = args
                    .iter()
                    .enumerate()
                    .map(|(i, a)| {
                        let a = a.as_ref()?;
                        Some(match i {
                            0 => Known::Meta(a.t().dtype(), a.t().shape.clone()),
                            _ => Known::Const(Arc::new(a.t().clone())),
                        })
                    })
                    .collect();
                let x = arg!(0);
                let params = layout::slice_params(attrs.as_ref(), &known, &x.shape)?;
                single(layout::slice(ctx, x, &params)?)
            }
            Op::Gather { axis } => single(layout::gather(ctx, arg!(0), arg!(1), *axis, shape())?),
            Op::Expand => single(layout::expand(ctx, arg!(0), shape())?),
            Op::Shape { start, end } => {
                let s = &arg!(0).shape;
                let (a, b) = layout::shape_range(s.len(), *start, *end);
                single(Tensor::i64(vec![b - a], s[a..b].iter().map(|v| *v as i64).collect()))
            }
            Op::ConstantOfShape(v) => {
                let n = crate::tensor::numel(&out[0].1);
                let data = match &v.data {
                    Data::F32(_) | Data::F16(_) => Data::F32(vec![v.to_f32_vec().first().copied().unwrap_or(0.0); n]),
                    Data::I64(x) => Data::I64(vec![x.first().copied().unwrap_or(0); n]),
                    Data::Bool(x) => Data::Bool(vec![x.first().copied().unwrap_or(false); n]),
                };
                single(Tensor { shape: shape(), data })
            }
            Op::Range => single(layout::range(arg!(0), arg!(1), arg!(2))?),
            Op::WeightedSum(w) => single(w.run(ctx, arg!(0), shape())?),
        }
    }
}

trait TransposeKnown<T> {
    fn transpose_known(self) -> Result<Option<T>>;
}

impl<T> TransposeKnown<T> for Option<Option<Result<T>>> {
    fn transpose_known(self) -> Result<Option<T>> {
        match self {
            None => Ok(None),
            Some(None) => bail!("Squeeze axes must be known before running"),
            Some(Some(r)) => r.map(Some),
        }
    }
}
