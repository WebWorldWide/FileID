//! The model graph: values, constants and nodes in execution order, and the load-time passes that
//! fold constants, drop no-op casts, fuse operator chains and pack weights.

use std::collections::HashMap;
use std::sync::Arc;

use crate::error::{Result, bail, ensure};
use crate::onnx;
use crate::ops::{
    Bin, ConvWeights, Ctx, FusedAct, Known, LinearWeights, Op, ReduceKind, Un, WeightedSum, batchnorm_params,
    dtype_from_onnx,
};
use crate::proto::FileSource;
use crate::tensor::{DType, Data, Tensor};

pub type ValueId = usize;

#[derive(Debug, Clone)]
pub struct Node {
    pub op: Op,
    pub inputs: Vec<Option<ValueId>>,
    pub outputs: Vec<ValueId>,
}

#[derive(Debug, Clone)]
pub struct Port {
    pub name: String,
    pub dtype: DType,
    /// `None` where the model leaves a dimension open.
    pub dims: Vec<Option<usize>>,
}

pub struct Graph {
    pub names: Vec<String>,
    pub consts: Vec<Option<Arc<Tensor>>>,
    pub dtypes: Vec<Option<DType>>,
    pub nodes: Vec<Node>,
    pub inputs: Vec<(ValueId, Port)>,
    pub outputs: Vec<(ValueId, Port)>,
    /// While building: product weights still in the model file, read when they are packed.
    lazy: Lazy,
}

/// Initializers read only as a matrix-product weight stay on disk until `fuse_linear` packs them
/// a block at a time, so loading never holds (and frees) an unpacked copy of every weight.
#[derive(Default)]
struct Lazy {
    tensors: Vec<Option<onnx::LazyTensor>>,
    source: Option<FileSource>,
    /// Read buffers reused across weights.
    block: Vec<f32>,
    half_block: Vec<u16>,
    bytes: Vec<u8>,
}

fn port(info: &onnx::ValueInfo) -> Result<Port> {
    let dims = info
        .dims
        .as_ref()
        .map(|d| {
            d.iter()
                .map(|d| {
                    if let onnx::Dim::Value(v) = d {
                        usize::try_from(*v).ok()
                    } else {
                        None
                    }
                })
                .collect()
        })
        .unwrap_or_default();
    Ok(Port {
        name: info.name.clone(),
        dtype: dtype_from_onnx(info.elem_type).unwrap_or(DType::F32),
        dims,
    })
}

fn constant_value(node: &onnx::Node) -> Result<Tensor> {
    let Some(attr) = node.attributes.first() else {
        bail!("Constant {:?} has no value", node.name)
    };
    Ok(match (attr.name.as_str(), &attr.value) {
        ("value", onnx::AttributeValue::Tensor(t)) => t.clone(),
        ("value_float", onnx::AttributeValue::Float(v)) => Tensor::scalar_f32(*v),
        ("value_int", onnx::AttributeValue::Int(v)) => Tensor::i64(Vec::new(), vec![*v]),
        ("value_floats", onnx::AttributeValue::Floats(v)) => Tensor::f32(vec![v.len()], v.clone()),
        ("value_ints", onnx::AttributeValue::Ints(v)) => Tensor::i64(vec![v.len()], v.clone()),
        (name, _) => bail!("Constant attribute {name} is not supported"),
    })
}

impl Graph {
    pub fn build(model: onnx::Model) -> Result<Graph> {
        Self::build_from(model, None)
    }

    /// [`Graph::build`] for a model parsed with `parse_model_file_lazy`, whose lazy initializers
    /// are read from `source`.
    pub(crate) fn build_from(model: onnx::Model, source: Option<FileSource>) -> Result<Graph> {
        let onnx::Model { opset, graph } = model;
        let mut ids: HashMap<String, ValueId> = HashMap::new();
        let mut g = Graph {
            names: Vec::new(),
            consts: Vec::new(),
            dtypes: Vec::new(),
            nodes: Vec::new(),
            inputs: Vec::new(),
            outputs: Vec::new(),
            lazy: Lazy {
                source,
                ..Lazy::default()
            },
        };
        let define = |g: &mut Graph, ids: &mut HashMap<String, ValueId>, name: &str| -> Result<ValueId> {
            ensure!(!ids.contains_key(name), "value {name:?} is defined twice");
            let id = g.names.len();
            g.names.push(name.to_owned());
            g.consts.push(None);
            g.dtypes.push(None);
            g.lazy.tensors.push(None);
            ids.insert(name.to_owned(), id);
            Ok(id)
        };
        for (name, tensor) in graph.initializers {
            let id = define(&mut g, &mut ids, &name)?;
            g.dtypes[id] = Some(tensor.dtype());
            g.consts[id] = Some(Arc::new(tensor));
        }
        ensure!(
            graph.lazy.is_empty() || g.lazy.source.is_some(),
            "lazy initializers need their model file"
        );
        for (name, tensor) in graph.lazy {
            let id = define(&mut g, &mut ids, &name)?;
            g.dtypes[id] = Some(DType::F32);
            g.lazy.tensors[id] = Some(tensor);
        }
        for info in &graph.inputs {
            if ids.contains_key(&info.name) {
                continue;
            }
            let id = define(&mut g, &mut ids, &info.name)?;
            let p = port(info)?;
            g.dtypes[id] = Some(p.dtype);
            g.inputs.push((id, p));
        }
        for node in &graph.nodes {
            if node.op_type == "Constant" && (node.domain.is_empty() || node.domain == "ai.onnx") {
                ensure!(node.outputs.len() == 1, "Constant {:?} needs one output", node.name);
                let t = constant_value(node)?;
                let id = define(&mut g, &mut ids, &node.outputs[0])?;
                g.dtypes[id] = Some(t.dtype());
                g.consts[id] = Some(Arc::new(t));
                continue;
            }
            let op = Op::parse(node, opset).map_err(|e| crate::Error::new(format!("node {:?}: {e}", node.name)))?;
            let mut inputs = Vec::with_capacity(node.inputs.len());
            for name in &node.inputs {
                if name.is_empty() {
                    inputs.push(None);
                } else {
                    match ids.get(name) {
                        Some(id) => inputs.push(Some(*id)),
                        None => bail!("node {:?} reads {name:?} before it is defined", node.name),
                    }
                }
            }
            let mut outputs = Vec::with_capacity(node.outputs.len());
            for name in &node.outputs {
                let name = if name.is_empty() {
                    format!("\u{0}unused{}", g.names.len())
                } else {
                    name.clone()
                };
                outputs.push(define(&mut g, &mut ids, &name)?);
            }
            ensure!(!outputs.is_empty(), "node {:?} has no outputs", node.name);
            g.nodes.push(Node { op, inputs, outputs });
        }
        for info in &graph.outputs {
            let Some(&id) = ids.get(&info.name) else {
                bail!("graph output {:?} is never produced", info.name)
            };
            let mut p = port(info)?;
            if let Some(t) = &g.consts[id] {
                p.dtype = t.dtype();
            } else if g.lazy.tensors[id].is_some() {
                p.dtype = DType::F32;
            }
            g.outputs.push((id, p));
        }
        ensure!(!g.outputs.is_empty(), "the graph has no outputs");
        g.read_lazy_unless_weights()?;
        g.infer_dtypes();
        g.widen_half(true);
        g.fold_constants()?;
        g.prune();
        g.drop_no_op_casts();
        g.fuse()?;
        g.prune();
        g.widen_half(false);
        g.lazy = Lazy::default();
        if std::env::var_os("FILEID_NN_PROFILE").is_some() {
            g.report_weights();
        }
        Ok(g)
    }

    fn infer_dtypes(&mut self) {
        for node in &self.nodes {
            let first = node.inputs.first().copied().flatten().and_then(|i| self.dtypes[i]);
            let dtype = match &node.op {
                Op::Cast(t) => Some(*t),
                Op::Binary(b) => first.map(|d| b.out_dtype(d)),
                Op::Shape { .. } | Op::ArgMax { .. } => Some(DType::I64),
                Op::ConstantOfShape(v) => Some(v.dtype()),
                Op::Where => node.inputs.get(1).copied().flatten().and_then(|i| self.dtypes[i]),
                Op::MatMul
                | Op::Gemm { .. }
                | Op::Conv(_)
                | Op::Linear(_)
                | Op::LayerNorm { .. }
                | Op::Softmax { .. } => Some(DType::F32),
                _ => first,
            };
            for &o in &node.outputs[..1] {
                self.dtypes[o] = dtype;
            }
        }
    }

    fn is_output(&self, v: ValueId) -> bool {
        self.outputs.iter().any(|(o, _)| *o == v)
    }

    fn consumers(&self) -> Vec<Vec<usize>> {
        let mut out = vec![Vec::new(); self.names.len()];
        for (i, node) in self.nodes.iter().enumerate() {
            for v in node.inputs.iter().flatten() {
                if out[*v].last() != Some(&i) {
                    out[*v].push(i);
                }
            }
        }
        out
    }

    /// Evaluates every node whose inputs are all constant.
    fn fold_constants(&mut self) -> Result<()> {
        let mut ctx = Ctx::default();
        let mut keep = Vec::with_capacity(self.nodes.len());
        for node in std::mem::take(&mut self.nodes) {
            let all_const = node
                .inputs
                .iter()
                .flatten()
                .all(|v| self.consts[*v].is_some() || self.lazy.tensors[*v].is_some())
                && !matches!(node.op, Op::Identity);
            if !all_const {
                keep.push(node);
                continue;
            }
            for v in node.inputs.iter().flatten() {
                self.read_lazy(*v)?;
            }
            let inputs: Vec<Option<Arc<Tensor>>> = node
                .inputs
                .iter()
                .map(|v| {
                    v.map(|v| {
                        let c = self.consts[v].clone().unwrap();
                        if c.is_half() {
                            Arc::new(Tensor::f32(c.shape.clone(), c.to_f32_vec()))
                        } else {
                            c
                        }
                    })
                })
                .collect();
            let known: Vec<Option<Known>> = inputs.iter().map(|c| c.clone().map(Known::Const)).collect();
            let metas = node.op.infer(&known)?;
            let args = inputs.iter().map(|c| c.as_deref().map(crate::ops::Arg::Ref)).collect();
            let values = node.op.run(&mut ctx, args, &metas)?;
            for (o, t) in node.outputs.iter().zip(values) {
                self.dtypes[*o] = Some(t.dtype());
                self.consts[*o] = Some(Arc::new(t));
            }
        }
        self.nodes = keep;
        Ok(())
    }

    /// Every float type is computed in f32 here, so float-to-float casts (the f16 graphs' many
    /// casts around normalization and softmax) and Identity nodes are rewired away.
    fn drop_no_op_casts(&mut self) {
        let mut alias: Vec<ValueId> = (0..self.names.len()).collect();
        let resolve = |alias: &Vec<ValueId>, mut v: ValueId| {
            while alias[v] != v {
                v = alias[v];
            }
            v
        };
        let mut keep = Vec::with_capacity(self.nodes.len());
        for mut node in std::mem::take(&mut self.nodes) {
            for v in node.inputs.iter_mut().flatten() {
                *v = resolve(&alias, *v);
            }
            let input = node.inputs.first().copied().flatten();
            let no_op = match &node.op {
                Op::Identity => true,
                Op::Cast(to) => input.is_some_and(|i| self.dtypes[i] == Some(*to)),
                _ => false,
            };
            if no_op && !self.is_output(node.outputs[0]) {
                alias[node.outputs[0]] = input.unwrap();
                continue;
            }
            keep.push(node);
        }
        self.nodes = keep;
    }

    fn scalar(&self, v: Option<ValueId>) -> Option<f32> {
        let t = self.consts[v?].as_ref()?;
        (t.len() == 1).then(|| t.to_f32_vec()[0])
    }

    fn other(node: &Node, v: ValueId) -> Option<Option<ValueId>> {
        match node.inputs.as_slice() {
            [Some(a), b] if *a == v => Some(*b),
            [a, Some(b)] if *b == v => Some(*a),
            _ => None,
        }
    }

    fn is_bin(node: &Node, op: Bin) -> bool {
        matches!(&node.op, Op::Binary(b) if *b == op)
    }

    fn fuse(&mut self) -> Result<()> {
        self.fuse_layer_norms();
        self.fuse_gelus();
        self.fuse_linear()?;
        self.fuse_conv()?;
        self.fuse_weighted_sums()?;
        Ok(())
    }

    /// The only consumer of `v`, if `v` is not a graph output.
    fn sole(&self, consumers: &[Vec<usize>], v: ValueId) -> Option<usize> {
        match consumers[v].as_slice() {
            [one] if !self.is_output(v) => Some(*one),
            _ => None,
        }
    }

    /// `ReduceMean → Sub → Pow 2 → ReduceMean → Add ε → Sqrt → Div → Mul γ → Add β` over the last
    /// axis, as opset-11 exports write LayerNorm.
    fn fuse_layer_norms(&mut self) {
        let consumers = self.consumers();
        let mut dead = vec![false; self.nodes.len()];
        let mut replace: Vec<(usize, Node)> = Vec::new();
        for (r1, node) in self.nodes.iter().enumerate() {
            let last_axis = |n: &Node| matches!(&n.op, Op::Reduce { kind: ReduceKind::Mean, axes: Some(a), keepdims: true, .. } if a.as_slice() == [-1]);
            if !last_axis(node) || dead[r1] {
                continue;
            }
            let Some(x) = node.inputs[0] else { continue };
            let found = (|| {
                let mean = node.outputs[0];
                let sub = self.sole(&consumers, mean)?;
                let sn = &self.nodes[sub];
                if !Self::is_bin(sn, Bin::Sub) || sn.inputs != [Some(x), Some(mean)] {
                    return None;
                }
                let d = sn.outputs[0];
                let users = &consumers[d];
                if users.len() != 2 || self.is_output(d) {
                    return None;
                }
                let (pow, div) = if Self::is_bin(&self.nodes[users[0]], Bin::Pow) {
                    (users[0], users[1])
                } else {
                    (users[1], users[0])
                };
                let pn = &self.nodes[pow];
                if !Self::is_bin(pn, Bin::Pow) || pn.inputs[0] != Some(d) || self.scalar(pn.inputs[1]) != Some(2.0) {
                    return None;
                }
                let r2 = self.sole(&consumers, pn.outputs[0])?;
                if !last_axis(&self.nodes[r2]) {
                    return None;
                }
                let add = self.sole(&consumers, self.nodes[r2].outputs[0])?;
                let an = &self.nodes[add];
                let eps = self
                    .scalar(Self::other(an, self.nodes[r2].outputs[0])?)
                    .filter(|_| Self::is_bin(an, Bin::Add))?;
                let sqrt = self.sole(&consumers, an.outputs[0])?;
                if !matches!(self.nodes[sqrt].op, Op::Unary(Un::Sqrt)) {
                    return None;
                }
                let dn = &self.nodes[div];
                if !Self::is_bin(dn, Bin::Div)
                    || dn.inputs != [Some(d), Some(self.nodes[sqrt].outputs[0])]
                    || self.sole(&consumers, self.nodes[sqrt].outputs[0]) != Some(div)
                {
                    return None;
                }
                let mul = self.sole(&consumers, dn.outputs[0])?;
                let mn = &self.nodes[mul];
                let gamma = Self::other(mn, dn.outputs[0])?
                    .filter(|g| self.consts[*g].is_some() && Self::is_bin(mn, Bin::Mul))?;
                let (beta, out, bias_node) = match self.sole(&consumers, mn.outputs[0]) {
                    Some(b) if Self::is_bin(&self.nodes[b], Bin::Add) => {
                        match Self::other(&self.nodes[b], mn.outputs[0]) {
                            Some(Some(beta)) if self.consts[beta].is_some() => {
                                (Some(beta), self.nodes[b].outputs[0], Some(b))
                            }
                            _ => (None, mn.outputs[0], None),
                        }
                    }
                    _ => (None, mn.outputs[0], None),
                };
                let mut chain = vec![sub, pow, r2, add, sqrt, div, mul];
                chain.extend(bias_node);
                Some((
                    Node {
                        op: Op::LayerNorm { axis: -1, epsilon: eps },
                        inputs: vec![Some(x), Some(gamma), beta],
                        outputs: vec![out],
                    },
                    chain,
                ))
            })();
            if let Some((fused, chain)) = found {
                if chain.iter().any(|c| dead[*c]) {
                    continue;
                }
                for c in chain {
                    dead[c] = true;
                }
                replace.push((r1, fused));
            }
        }
        for (i, node) in replace {
            self.nodes[i] = node;
        }
        self.remove(&dead);
    }

    /// Exact GELU (`Div → Erf → Add 1 → Mul x → Mul ½`) and quick GELU (`Mul α → Sigmoid → Mul x`).
    fn fuse_gelus(&mut self) {
        let consumers = self.consumers();
        let mut dead = vec![false; self.nodes.len()];
        let mut replace: Vec<(usize, Node)> = Vec::new();
        for (i, node) in self.nodes.iter().enumerate() {
            let found = match node.op {
                Op::Unary(Un::Erf) => (|| {
                    let erf_in = node.inputs[0]?;
                    let div = self.nodes.iter().position(|n| n.outputs[0] == erf_in)?;
                    let dn = &self.nodes[div];
                    let x = dn.inputs[0]?;
                    if !Self::is_bin(dn, Bin::Div) {
                        return None;
                    }
                    let divisor = self.scalar(dn.inputs[1])?;
                    if self.sole(&consumers, erf_in) != Some(i) {
                        return None;
                    }
                    let add = self.sole(&consumers, node.outputs[0])?;
                    let an = &self.nodes[add];
                    if !Self::is_bin(an, Bin::Add) || self.scalar(Self::other(an, node.outputs[0])?) != Some(1.0) {
                        return None;
                    }
                    let m1 = self.sole(&consumers, an.outputs[0])?;
                    let m1n = &self.nodes[m1];
                    if !Self::is_bin(m1n, Bin::Mul) || Self::other(m1n, an.outputs[0])? != Some(x) {
                        return None;
                    }
                    let m2 = self.sole(&consumers, m1n.outputs[0])?;
                    let m2n = &self.nodes[m2];
                    if !Self::is_bin(m2n, Bin::Mul) || self.scalar(Self::other(m2n, m1n.outputs[0])?) != Some(0.5) {
                        return None;
                    }
                    Some((
                        div,
                        Node {
                            op: Op::Unary(Un::Gelu { divisor }),
                            inputs: vec![Some(x)],
                            outputs: vec![m2n.outputs[0]],
                        },
                        vec![i, add, m1, m2],
                    ))
                })(),
                Op::Unary(Un::Sigmoid) => (|| {
                    let s_in = node.inputs[0]?;
                    let m0 = self.nodes.iter().position(|n| n.outputs[0] == s_in)?;
                    let m0n = &self.nodes[m0];
                    if !Self::is_bin(m0n, Bin::Mul) || self.sole(&consumers, s_in) != Some(i) {
                        return None;
                    }
                    let (x, alpha) = match (m0n.inputs[0], m0n.inputs[1]) {
                        (Some(a), b) if self.scalar(b).is_some() => (a, self.scalar(b)?),
                        (a, Some(b)) if self.scalar(a).is_some() => (b, self.scalar(a)?),
                        _ => return None,
                    };
                    let m1 = self.sole(&consumers, node.outputs[0])?;
                    let m1n = &self.nodes[m1];
                    if !Self::is_bin(m1n, Bin::Mul) || Self::other(m1n, node.outputs[0])? != Some(x) {
                        return None;
                    }
                    Some((
                        m0,
                        Node {
                            op: Op::Unary(Un::QuickGelu { alpha }),
                            inputs: vec![Some(x)],
                            outputs: vec![m1n.outputs[0]],
                        },
                        vec![i, m1],
                    ))
                })(),
                _ => None,
            };
            if let Some((at, fused, chain)) = found {
                if dead[at] || chain.iter().any(|c| dead[*c]) {
                    continue;
                }
                for c in chain {
                    dead[c] = true;
                }
                dead[at] = false;
                replace.push((at, fused));
            }
        }
        for (i, node) in replace {
            self.nodes[i] = node;
        }
        self.remove(&dead);
    }

    /// `MatMul` / `Gemm` by a constant matrix becomes a packed product; a following bias `Add` and
    /// `Relu` fold into it.
    fn fuse_linear(&mut self) -> Result<()> {
        let consumers = self.consumers();
        let mut dead = vec![false; self.nodes.len()];
        for i in 0..self.nodes.len() {
            let node = &self.nodes[i];
            let (x, wv, alpha, k, n, rs, cs, mut bias) = match &node.op {
                Op::MatMul => {
                    let (Some(x), Some(wv)) = (node.inputs[0], node.inputs[1]) else {
                        continue;
                    };
                    let Some((shape, dtype)) = self.weight_meta(wv) else {
                        continue;
                    };
                    if shape.len() != 2 || dtype != DType::F32 || self.dtypes[x] != Some(DType::F32) {
                        continue;
                    }
                    let (k, n) = (shape[0], shape[1]);
                    (x, wv, 1.0, k, n, n, 1, None)
                }
                Op::Gemm {
                    alpha,
                    beta,
                    trans_a: false,
                    trans_b,
                } => {
                    let (Some(x), Some(wv)) = (node.inputs[0], node.inputs[1]) else {
                        continue;
                    };
                    let Some((shape, _)) = self.weight_meta(wv) else {
                        continue;
                    };
                    if shape.len() != 2 {
                        continue;
                    }
                    let (k, n, rs, cs) = if *trans_b {
                        (shape[1], shape[0], 1, shape[1])
                    } else {
                        (shape[0], shape[1], shape[1], 1)
                    };
                    let bias = match node.inputs.get(2).copied().flatten() {
                        None => None,
                        Some(c) => match &self.consts[c] {
                            Some(c) if c.len() == n => Some(c.as_f32()?.iter().map(|v| v * beta).collect::<Vec<f32>>()),
                            _ => continue,
                        },
                    };
                    (x, wv, *alpha, k, n, rs, cs, bias)
                }
                _ => continue,
            };
            let mut out = node.outputs[0];
            let mut act = FusedAct::None;
            if bias.is_none()
                && let Some(a) = self.sole(&consumers, out)
                && Self::is_bin(&self.nodes[a], Bin::Add)
                && let Some(Some(b)) = Self::other(&self.nodes[a], out)
                && let Some(t) = &self.consts[b]
                && t.len() == n
                && t.dtype() == DType::F32
                && t.shape.last() == Some(&n)
            {
                bias = Some(t.as_f32()?.to_vec());
                dead[a] = true;
                out = self.nodes[a].outputs[0];
            }
            if let Some(r) = self.sole(&consumers, out)
                && matches!(self.nodes[r].op, Op::Unary(Un::Relu))
            {
                act = FusedAct::Relu;
                dead[r] = true;
                out = self.nodes[r].outputs[0];
            }
            let packed = if alpha == 1.0 {
                self.pack_lazy(wv, k, n, rs, cs)?
            } else {
                None
            };
            let mut weights = match packed {
                Some(packed) => LinearWeights::packed(packed, k, n, bias),
                None => {
                    self.read_lazy(wv)?;
                    let Some(w) = self.consts[wv].clone() else {
                        bail!("product weight {:?} has no values", self.names[wv])
                    };
                    let w = if alpha == 1.0 {
                        w
                    } else {
                        Arc::new(Tensor::f32(
                            w.shape.clone(),
                            w.to_f32_vec().iter().map(|v| v * alpha).collect(),
                        ))
                    };
                    match &w.data {
                        Data::F16(half) => LinearWeights::new_half(half, k, n, rs, cs, bias),
                        _ => LinearWeights::new(w.as_f32()?, k, n, rs, cs, bias),
                    }
                }
            };
            self.release(&consumers, wv);
            weights.act = act;
            self.nodes[i] = Node {
                op: Op::Linear(Arc::new(weights)),
                inputs: vec![Some(x)],
                outputs: vec![out],
            };
        }
        self.remove(&dead);
        for (v, readers) in self.consumers().iter().enumerate() {
            if !readers.is_empty() || self.is_output(v) {
                self.read_lazy(v)?;
            }
        }
        Ok(())
    }

    /// Constant-weight convolutions are packed, with a following BatchNormalization folded into
    /// the weights and a Relu or PRelu into the epilogue; lone BatchNormalizations become a
    /// per-channel affine.
    fn fuse_conv(&mut self) -> Result<()> {
        let consumers = self.consumers();
        let mut dead = vec![false; self.nodes.len()];
        for i in 0..self.nodes.len() {
            let node = &self.nodes[i];
            if let Op::BatchNorm { epsilon } = node.op
                && node.inputs[1..]
                    .iter()
                    .all(|v| v.is_some_and(|v| self.consts[v].is_some()))
            {
                let p = |j: usize| self.consts[node.inputs[j].unwrap()].clone().unwrap();
                let (s, b) = batchnorm_params(&p(1), &p(2), &p(3), &p(4), epsilon)?;
                self.nodes[i].op = Op::Affine(Arc::new((s, b)));
                self.nodes[i].inputs.truncate(1);
                continue;
            }
            let Op::Conv(conv) = &node.op else { continue };
            let (Some(x), Some(wv)) = (node.inputs[0], node.inputs.get(1).copied().flatten()) else {
                continue;
            };
            let Some(w) = self.consts[wv].clone() else { continue };
            let bias = match node.inputs.get(2).copied().flatten() {
                None => None,
                Some(b) => match &self.consts[b] {
                    Some(b) => Some(b.as_f32()?.to_vec()),
                    None => continue,
                },
            };
            if w.shape.len() != 4 || w.dtype() != DType::F32 {
                continue;
            }
            let co = w.shape[0];
            let mut weight = w.as_ref().clone();
            let mut bias = bias;
            let mut out = node.outputs[0];
            if let Some(bn) = self.sole(&consumers, out)
                && let Op::BatchNorm { epsilon } = self.nodes[bn].op
                && self.nodes[bn].inputs[1..]
                    .iter()
                    .all(|v| v.is_some_and(|v| self.consts[v].is_some()))
            {
                let p = |j: usize| self.consts[self.nodes[bn].inputs[j].unwrap()].clone().unwrap();
                let (s, b) = batchnorm_params(&p(1), &p(2), &p(3), &p(4), epsilon)?;
                ensure!(
                    s.len() == co,
                    "BatchNormalization after Conv has {} channels, expected {co}",
                    s.len()
                );
                let per = weight.len() / co;
                if let Data::F32(wd) = &mut weight.data {
                    for (c, chunk) in wd.chunks_mut(per).enumerate() {
                        chunk.iter_mut().for_each(|v| *v *= s[c]);
                    }
                }
                let old = bias.unwrap_or_else(|| vec![0.0; co]);
                bias = Some(old.iter().zip(&s).zip(&b).map(|((o, s), b)| o * s + b).collect());
                dead[bn] = true;
                out = self.nodes[bn].outputs[0];
            }
            // ONNX Runtime fuses `Conv → Add` into one convolution that accumulates onto the other
            // addend before its bias, which rounds differently from adding after; do the same.
            let mut residual = None;
            if conv.attrs.group == 1
                && (co, w.shape[1]) != (1, 1)
                && let Some(a) = self.sole(&consumers, out)
                && let Op::Binary(Bin::Add) = self.nodes[a].op
                && let [Some(p), Some(q)] = self.nodes[a].inputs[..]
                && p != q
            {
                let z = if p == out { q } else { p };
                if self.consts[z].is_none() {
                    residual = Some((z, a));
                    out = self.nodes[a].outputs[0];
                }
            }
            let mut act = FusedAct::None;
            if let Some(a) = self.sole(&consumers, out) {
                let an = &self.nodes[a];
                match &an.op {
                    Op::Unary(Un::Relu) => {
                        act = FusedAct::Relu;
                        dead[a] = true;
                        out = an.outputs[0];
                    }
                    Op::PRelu if an.inputs[0] == Some(out) => {
                        if let Some(Some(s)) = an.inputs.get(1)
                            && let Some(t) = &self.consts[*s]
                            && (t.len() == co || t.len() == 1)
                            && t.shape.iter().rev().skip_while(|d| **d == 1).count() <= 1
                        {
                            let v = t.as_f32()?;
                            act = FusedAct::Prelu(if v.len() == 1 { vec![v[0]; co] } else { v.to_vec() });
                            dead[a] = true;
                            out = an.outputs[0];
                        }
                    }
                    _ => {}
                }
            }
            let mut packed = ConvWeights::packed(conv.attrs.clone(), &weight, bias, act)?;
            packed.residual = residual.is_some();
            drop((w, weight));
            self.release(&consumers, wv);
            // A fused residual may be computed after the convolution's input, so the node takes the
            // Add's place, where both are ready.
            let at = residual.map_or(i, |(_, add)| add);
            if at != i {
                dead[i] = true;
            }
            self.nodes[at] = Node {
                op: Op::Conv(Arc::new(packed)),
                inputs: std::iter::once(Some(x)).chain(residual.map(|(z, _)| Some(z))).collect(),
                outputs: vec![out],
            };
        }
        self.remove(&dead);
        Ok(())
    }

    /// `ReduceSum(Mul(a, table), d axis)` with a constant `[1, t, d, e]` table (RAM++'s label
    /// embedding pooling) runs without the `t·d·e` intermediate.
    fn fuse_weighted_sums(&mut self) -> Result<()> {
        let consumers = self.consumers();
        let mut dead = vec![false; self.nodes.len()];
        for i in 0..self.nodes.len() {
            let node = &self.nodes[i];
            if !Self::is_bin(node, Bin::Mul) {
                continue;
            }
            let (a, table) = match (node.inputs[0], node.inputs[1]) {
                (Some(a), Some(t)) if self.consts[t].is_some() && self.consts[a].is_none() => (a, t),
                (Some(t), Some(a)) if self.consts[t].is_some() && self.consts[a].is_none() => (a, t),
                _ => continue,
            };
            let shape = self.consts[table].as_ref().unwrap().shape.clone();
            if shape.len() != 4 || shape[0] != 1 || self.dtypes[table] != Some(DType::F32) {
                continue;
            }
            let Some(r) = self.sole(&consumers, node.outputs[0]) else {
                continue;
            };
            let rn = &self.nodes[r];
            let axes = match &rn.op {
                Op::Reduce {
                    kind: ReduceKind::Sum,
                    axes,
                    keepdims: false,
                    ..
                } => match axes {
                    Some(a) => a.clone(),
                    None => match rn.inputs.get(1).copied().flatten().and_then(|v| self.consts[v].clone()) {
                        Some(a) => a.to_i64_vec()?,
                        None => continue,
                    },
                },
                _ => continue,
            };
            if axes != [2] && axes != [-2] {
                continue;
            }
            let t = if consumers[table].len() == 1 && !self.is_output(table) {
                self.consts[table].take().unwrap()
            } else {
                self.consts[table].clone().unwrap()
            };
            let table_data = match Arc::try_unwrap(t) {
                Ok(owned) => owned.data,
                Err(shared) => shared.data.clone(),
            };
            let ws = WeightedSum {
                t: shape[1],
                d: shape[2],
                e: shape[3],
                table: table_data,
            };
            let rn = &self.nodes[r];
            let out = rn.outputs[0];
            dead[r] = true;
            self.nodes[i] = Node {
                op: Op::WeightedSum(Arc::new(ws)),
                inputs: vec![Some(a)],
                outputs: vec![out],
            };
        }
        self.remove(&dead);
        Ok(())
    }

    fn report_weights(&self) {
        let consts: usize = self.consts.iter().flatten().map(|t| t.len() * 4).sum();
        let mut big: Vec<(&str, usize)> = Vec::new();
        for node in &self.nodes {
            let bytes = match &node.op {
                Op::Linear(w) => w.weight.bytes(),
                Op::WeightedSum(w) => w.table.len() * if matches!(w.table, Data::F16(_)) { 2 } else { 4 },
                _ => continue,
            };
            match big.iter_mut().find(|(op, _)| *op == node.op.name()) {
                Some((_, total)) => *total += bytes,
                None => big.push((node.op.name(), bytes)),
            }
        }
        eprintln!("fileid-nn weights: consts {} MB, fused {big:?}", consts >> 20);
    }

    /// Widens half-precision constants to f32. Before fusion (`keep_weights`), constants read only as
    /// a matrix-product weight or a product operand stay half precision for the fusions to pack.
    fn widen_half(&mut self, keep_weights: bool) {
        let mut weight_only = vec![keep_weights; self.names.len()];
        if keep_weights {
            for node in &self.nodes {
                for (slot, v) in node.inputs.iter().enumerate() {
                    let Some(v) = v else { continue };
                    let as_weight = match node.op {
                        Op::MatMul | Op::Gemm { .. } => slot == 1,
                        Op::Binary(Bin::Mul) => true,
                        _ => false,
                    };
                    weight_only[*v] &= as_weight;
                }
            }
            for (o, _) in &self.outputs {
                weight_only[*o] = false;
            }
        }
        for (v, c) in self.consts.iter_mut().enumerate() {
            if let Some(t) = c
                && t.is_half()
                && !weight_only[v]
            {
                *c = Some(Arc::new(Tensor::f32(t.shape.clone(), t.to_f32_vec())));
            }
        }
    }

    /// Drops constant `v` once its only reader has taken what it needs.
    fn release(&mut self, consumers: &[Vec<usize>], v: ValueId) {
        if consumers[v].len() == 1 && !self.is_output(v) {
            self.consts[v] = None;
            self.lazy.tensors[v] = None;
        }
    }

    /// Reads lazy initializer `v` into its own allocation, as an eagerly parsed constant.
    fn read_lazy(&mut self, v: ValueId) -> Result<()> {
        if let Some(t) = self.lazy.tensors[v].take() {
            let mut data = Data::F32(Vec::new());
            t.read(
                self.lazy.source.as_mut().expect("lazy tensors keep their file"),
                &mut data,
            )?;
            self.consts[v] = Some(Arc::new(Tensor { shape: t.shape, data }));
        }
        Ok(())
    }

    /// Reads every lazy initializer that something other than a product's weight input reads.
    fn read_lazy_unless_weights(&mut self) -> Result<()> {
        let mut weight_only = vec![true; self.names.len()];
        for node in &self.nodes {
            for (slot, v) in node.inputs.iter().enumerate() {
                let Some(v) = *v else { continue };
                weight_only[v] &=
                    slot == 1 && matches!(node.op, Op::MatMul | Op::Gemm { .. }) && node.inputs[0] != Some(v);
            }
        }
        for (o, _) in &self.outputs {
            weight_only[*o] = false;
        }
        for (v, weight) in weight_only.into_iter().enumerate() {
            if !weight {
                self.read_lazy(v)?;
            }
        }
        Ok(())
    }

    /// Shape and type of constant or lazy weight `v`.
    fn weight_meta(&self, v: ValueId) -> Option<(Vec<usize>, DType)> {
        match (&self.consts[v], &self.lazy.tensors[v]) {
            (Some(t), _) => Some((t.shape.clone(), t.dtype())),
            (None, Some(t)) => Some((t.shape.clone(), DType::F32)),
            (None, None) => None,
        }
    }

    /// Packs lazy weight `v` straight from the file, or `None` when it is not stored in an order
    /// [`gemm::pack_b_streamed`] reads.
    fn pack_lazy(
        &mut self,
        v: ValueId,
        k: usize,
        n: usize,
        rs: usize,
        cs: usize,
    ) -> Result<Option<crate::gemm::Packed>> {
        let Some(t) = self.lazy.tensors[v].clone() else {
            return Ok(None);
        };
        if self.consts[v].is_some() || !crate::gemm::streams(k, n, rs, cs) {
            return Ok(None);
        }
        let Lazy {
            source,
            block,
            half_block,
            bytes,
            ..
        } = &mut self.lazy;
        let src = source.as_mut().expect("lazy tensors keep their file");
        Ok(Some(if t.is_half() {
            crate::gemm::pack_b_half_streamed(k, n, rs, cs, half_block, |start, out| {
                t.read_half(src, start, out, bytes)
            })?
        } else {
            crate::gemm::pack_b_streamed(k, n, rs, cs, block, |start, out| t.read_f32(src, start, out, bytes))?
        }))
    }

    fn remove(&mut self, dead: &[bool]) {
        let mut i = 0;
        self.nodes.retain(|_| {
            i += 1;
            !dead[i - 1]
        });
    }

    /// Drops nodes nothing reads and constants no node reads.
    fn prune(&mut self) {
        let mut live = vec![false; self.names.len()];
        for (o, _) in &self.outputs {
            live[*o] = true;
        }
        let mut keep = vec![false; self.nodes.len()];
        for (i, node) in self.nodes.iter().enumerate().rev() {
            if node.outputs.iter().any(|o| live[*o]) {
                keep[i] = true;
                for v in node.inputs.iter().flatten() {
                    live[*v] = true;
                }
            }
        }
        let dead: Vec<bool> = keep.iter().map(|k| !k).collect();
        self.remove(&dead);
        for (v, c) in self.consts.iter_mut().enumerate() {
            if !live[v] {
                *c = None;
                self.lazy.tensors[v] = None;
            }
        }
    }
}
