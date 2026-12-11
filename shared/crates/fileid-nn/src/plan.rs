//! Specializes the graph to concrete input shapes: every shape computation folds to a constant,
//! every remaining node gets its output shapes, and each value's last reader is recorded so the
//! executor can hand buffers on and recycle them.

use std::sync::{Arc, Mutex};

use crate::arena::Layout;
use crate::error::{Result, bail, ensure};
use crate::graph::{Graph, ValueId};
use crate::ops::{Arg, Ctx, Known, Op, Source};
use crate::tensor::{DType, Tensor};

pub struct Step {
    node: usize,
    inputs: Vec<Option<ValueId>>,
    outputs: Vec<ValueId>,
    metas: Vec<(DType, Vec<usize>)>,
    /// Per input: its type and shape.
    in_metas: Vec<Option<(DType, Vec<usize>)>>,
    /// Per input: this step is its last reader and reads it once, so it may take the buffer.
    own: Vec<bool>,
    /// Runtime inputs whose last reader is this step.
    release: Vec<ValueId>,
}

pub struct Plan {
    pub key: Vec<(DType, Vec<usize>)>,
    steps: Vec<Step>,
    folded: Vec<Option<Arc<Tensor>>>,
    outputs: Vec<ValueId>,
    /// Buffer layouts per pool width (an operator may take a different path, and ask for different
    /// scratch, when it runs on one thread); `None` where the requests cannot be foreseen or a run
    /// left the layout.
    layouts: Mutex<Vec<(usize, Option<Arc<Layout>>)>>,
}

impl Plan {
    pub fn build(graph: &Graph, inputs: &[(DType, Vec<usize>)]) -> Result<Plan> {
        ensure!(
            inputs.len() == graph.inputs.len(),
            "the model takes {} inputs, got {}",
            graph.inputs.len(),
            inputs.len()
        );
        let mut known: Vec<Option<Known>> = graph.consts.iter().map(|c| c.clone().map(Known::Const)).collect();
        for ((id, port), (dtype, shape)) in graph.inputs.iter().zip(inputs) {
            ensure!(
                port.dtype == *dtype,
                "input {:?} must be {:?}, got {dtype:?}",
                port.name,
                port.dtype
            );
            ensure!(
                port.dims.is_empty() || port.dims.len() == shape.len(),
                "input {:?} must have rank {}, got shape {shape:?}",
                port.name,
                port.dims.len()
            );
            for (want, got) in port.dims.iter().zip(shape) {
                ensure!(
                    want.is_none_or(|w| w == *got),
                    "input {:?} must have shape {:?}, got {shape:?}",
                    port.name,
                    port.dims
                );
            }
            known[*id] = Some(Known::Meta(*dtype, shape.clone()));
        }
        let mut folded: Vec<Option<Arc<Tensor>>> = vec![None; graph.names.len()];
        let mut ctx = Ctx::default();
        let mut steps = Vec::new();
        for (index, node) in graph.nodes.iter().enumerate() {
            let args: Vec<Option<Known>> = node
                .inputs
                .iter()
                .map(|v| match v {
                    None => Ok(None),
                    Some(v) => match &known[*v] {
                        Some(k) => Ok(Some(k.clone())),
                        None => bail!("value {:?} is read before it is computed", graph.names[*v]),
                    },
                })
                .collect::<Result<_>>()?;
            let context = |e: crate::Error| {
                crate::Error::new(format!("{} {:?}: {e}", node.op.name(), graph.names[node.outputs[0]]))
            };
            let all_const = args.iter().flatten().all(|k| matches!(k, Known::Const(_)));
            if let Op::Shape { start, end } = node.op {
                let shape = args[0].as_ref().unwrap().shape();
                let (a, b) = crate::ops::layout_shape_range(shape.len(), start, end);
                let t = Arc::new(Tensor::i64(
                    vec![b - a],
                    shape[a..b].iter().map(|v| *v as i64).collect(),
                ));
                folded[node.outputs[0]] = Some(t.clone());
                known[node.outputs[0]] = Some(Known::Const(t));
                continue;
            }
            let metas = node.op.infer(&args).map_err(context)?;
            ensure!(
                metas.len() == node.outputs.len(),
                "{} produces {} outputs, the graph names {}",
                node.op.name(),
                metas.len(),
                node.outputs.len()
            );
            if all_const && !metas.iter().any(|(_, s)| crate::tensor::numel(s) > 1 << 16) {
                let run_args = args
                    .iter()
                    .map(|k| k.as_ref().map(|k| Arg::Ref(k.value().unwrap())))
                    .collect();
                let values = node.op.run(&mut ctx, run_args, &metas).map_err(context)?;
                for (o, t) in node.outputs.iter().zip(values) {
                    let t = Arc::new(t);
                    folded[*o] = Some(t.clone());
                    known[*o] = Some(Known::Const(t));
                }
                continue;
            }
            for (o, (d, s)) in node.outputs.iter().zip(&metas) {
                known[*o] = Some(Known::Meta(*d, s.clone()));
            }
            steps.push(Step {
                node: index,
                inputs: node.inputs.clone(),
                outputs: node.outputs.clone(),
                metas,
                in_metas: args.iter().map(|k| k.as_ref().map(|k| (k.dtype(), k.shape().to_vec()))).collect(),
                own: Vec::new(),
                release: Vec::new(),
            });
        }
        let outputs: Vec<ValueId> = graph.outputs.iter().map(|(o, _)| *o).collect();
        for o in &outputs {
            ensure!(
                known[*o].is_some(),
                "graph output {:?} is never computed",
                graph.names[*o]
            );
        }
        let runtime = |v: ValueId| graph.consts[v].is_none() && folded[v].is_none();
        let mut last = vec![usize::MAX; graph.names.len()];
        for (si, step) in steps.iter().enumerate() {
            for v in step.inputs.iter().flatten() {
                last[*v] = si;
            }
        }
        for o in &outputs {
            last[*o] = usize::MAX;
        }
        for (si, step) in steps.iter_mut().enumerate() {
            step.own = step
                .inputs
                .iter()
                .map(|v| {
                    v.is_some_and(|v| {
                        runtime(v) && last[v] == si && step.inputs.iter().flatten().filter(|w| **w == v).count() == 1
                    })
                })
                .collect();
            let mut release: Vec<ValueId> = step
                .inputs
                .iter()
                .flatten()
                .copied()
                .filter(|v| runtime(*v) && last[*v] == si)
                .collect();
            release.sort_unstable();
            release.dedup();
            step.release = release;
        }
        Ok(Plan {
            key: inputs.to_vec(),
            steps,
            folded,
            outputs,
            layouts: Mutex::new(Vec::new()),
        })
    }

    fn layouts(&self) -> std::sync::MutexGuard<'_, Vec<(usize, Option<Arc<Layout>>)>> {
        self.layouts.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// The layout for runs on a pool `width` threads wide, planned on first use.
    fn layout(&self, graph: &Graph, width: usize) -> Option<Arc<Layout>> {
        if let Some((_, layout)) = self.layouts().iter().find(|(w, _)| *w == width) {
            return layout.clone();
        }
        let layout = self.requests(graph, width).map(|r| Arc::new(Layout::plan(&r)));
        let mut layouts = self.layouts();
        if !layouts.iter().any(|(w, _)| *w == width) {
            layouts.push((width, layout.clone()));
        }
        layout
    }

    /// Every buffer a run asks the session for, in order: its length, and the ticks it is taken
    /// and given back (`None` for a buffer that outlives the run).
    fn requests(&self, graph: &Graph, width: usize) -> Option<Vec<(usize, usize, Option<usize>)>> {
        // The request whose buffer holds each value now.
        let mut holder: Vec<Option<usize>> = vec![None; graph.names.len()];
        let mut requests: Vec<(usize, usize, Option<usize>)> = Vec::new();
        let mut clock = 0;
        let mut tick = || {
            clock += 1;
            clock - 1
        };
        for step in &self.steps {
            let inputs: Vec<Option<(DType, &[usize], Option<&Tensor>)>> = step
                .inputs
                .iter()
                .zip(&step.in_metas)
                .map(|(v, meta)| {
                    let (v, (dtype, shape)) = ((*v)?, meta.as_ref()?);
                    let value = graph.consts[v].as_deref().or(self.folded[v].as_deref());
                    Some((*dtype, shape.as_slice(), value))
                })
                .collect();
            let node = &graph.nodes[step.node];
            let (source, scratch) = node.op.buffers(&inputs, &step.own, &step.metas, width)?;
            let output = match source {
                Source::Alloc => {
                    requests.push((crate::tensor::numel(&step.metas[0].1), tick(), None));
                    Some(requests.len() - 1)
                }
                Source::Reuse(i) if step.own.get(i) == Some(&true) => step.inputs[i].and_then(|v| holder[v].take()),
                Source::Reuse(_) => return None,
                Source::Elsewhere => None,
            };
            for len in scratch {
                let taken = tick();
                requests.push((len, taken, Some(tick())));
            }
            for (v, own) in step.inputs.iter().zip(&step.own) {
                if let (Some(v), true) = (v, own)
                    && let Some(r) = holder[*v].take()
                {
                    requests[r].2 = Some(tick());
                }
            }
            for v in &step.release {
                if let Some(r) = holder[*v].take() {
                    requests[r].2 = Some(tick());
                }
            }
            holder[step.outputs[0]] = output;
        }
        Some(requests)
    }

    pub fn run(
        &self,
        graph: &Graph,
        ctx: &mut Ctx,
        values: &mut Vec<Option<Tensor>>,
        inputs: Vec<Tensor>,
    ) -> Result<Vec<Tensor>> {
        values.clear();
        values.resize_with(graph.names.len(), || None);
        for ((id, _), t) in graph.inputs.iter().zip(inputs) {
            values[*id] = Some(t);
        }
        let width = crate::pool::width();
        ctx.begin(self.layout(graph, width));
        let outputs = self.execute(graph, ctx, values);
        if ctx.end() {
            debug_assert!(outputs.is_err(), "a run left its plan's buffer layout");
            for (w, layout) in self.layouts().iter_mut() {
                if *w == width {
                    *layout = None;
                }
            }
        }
        outputs
    }

    fn execute(&self, graph: &Graph, ctx: &mut Ctx, values: &mut [Option<Tensor>]) -> Result<Vec<Tensor>> {
        let profile = profiling();
        let mut timings: Vec<(String, f64)> = Vec::new();
        for step in &self.steps {
            let node = &graph.nodes[step.node];
            let started = profile.then(std::time::Instant::now);
            let mut owned: Vec<Option<Tensor>> = step
                .inputs
                .iter()
                .zip(&step.own)
                .map(|(v, own)| if *own { values[v.unwrap()].take() } else { None })
                .collect();
            let result = {
                let args: Vec<Option<Arg<'_>>> = step
                    .inputs
                    .iter()
                    .zip(owned.iter_mut())
                    .map(|(v, own)| {
                        let v = (*v)?;
                        if let Some(t) = own.take() {
                            return Some(Arg::Own(t));
                        }
                        let t = graph.consts[v]
                            .as_deref()
                            .or(self.folded[v].as_deref())
                            .or(values[v].as_ref())?;
                        Some(Arg::Ref(t))
                    })
                    .collect();
                if args.iter().zip(&step.inputs).any(|(a, v)| a.is_none() && v.is_some()) {
                    bail!("{}: an input was not computed", node.op.name());
                }
                node.op.run(ctx, args, &step.metas)
            };
            let outs = result.map_err(|e| {
                crate::Error::new(format!("{} {:?}: {e}", node.op.name(), graph.names[step.outputs[0]]))
            })?;
            for v in &step.release {
                if let Some(t) = values[*v].take() {
                    ctx.recycle(t);
                }
            }
            ensure!(
                outs.len() == step.outputs.len(),
                "{} returned {} outputs",
                node.op.name(),
                outs.len()
            );
            for ((o, t), (dtype, shape)) in step.outputs.iter().zip(outs).zip(&step.metas) {
                ensure!(
                    t.shape == *shape && t.dtype() == *dtype && t.len() == crate::tensor::numel(shape),
                    "{} {:?} produced {:?} {:?}, planned {dtype:?} {shape:?}",
                    node.op.name(),
                    graph.names[*o],
                    t.dtype(),
                    t.shape
                );
                values[*o] = Some(t);
            }
            if let Some(started) = started {
                timings.push((
                    format!("{} {:?}", node.op.name(), step.metas[0].1),
                    started.elapsed().as_secs_f64() * 1e3,
                ));
            }
        }
        if profile {
            report(&timings);
        }
        self.outputs
            .iter()
            .map(|o| {
                if let Some(t) = values[*o].take() {
                    return Ok(t);
                }
                match graph.consts[*o].as_deref().or(self.folded[*o].as_deref()) {
                    Some(t) => Ok(t.clone()),
                    None => bail!("graph output {:?} was not computed", graph.names[*o]),
                }
            })
            .collect()
    }
}

fn profiling() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("FILEID_NN_PROFILE").is_some())
}

/// Stable, like `sort_by`; the profile report is opt-in and short, so insertion sort instead of a `slice::sort` copy.
fn slowest_first(rows: &mut [(&str, (f64, usize))]) {
    for i in 1..rows.len() {
        let mut j = i;
        while j > 0 && rows[j - 1].1.0.total_cmp(&rows[j].1.0).is_lt() {
            rows.swap(j - 1, j);
            j -= 1;
        }
    }
}

fn report(timings: &[(String, f64)]) {
    let mut by_op: std::collections::BTreeMap<&str, (f64, usize)> = std::collections::BTreeMap::new();
    let mut by_shape: std::collections::BTreeMap<&str, (f64, usize)> = std::collections::BTreeMap::new();
    for (key, ms) in timings {
        let op = key.split(' ').next().unwrap_or("");
        let e = by_op.entry(op).or_default();
        e.0 += ms;
        e.1 += 1;
        let e = by_shape.entry(key.as_str()).or_default();
        e.0 += ms;
        e.1 += 1;
    }
    let total: f64 = timings.iter().map(|(_, ms)| ms).sum();
    let mut ops: Vec<_> = by_op.into_iter().collect();
    slowest_first(&mut ops);
    eprintln!("fileid-nn profile: {total:.2} ms in {} steps", timings.len());
    for (op, (ms, n)) in ops {
        eprintln!("  {ms:9.3} ms {n:5}x {op}");
    }
    let mut shapes: Vec<_> = by_shape.into_iter().collect();
    slowest_first(&mut shapes);
    for (key, (ms, n)) in shapes.into_iter().take(12) {
        eprintln!("  {ms:9.3} ms {n:5}x {key}");
    }
}
