//! FileID's own ONNX runtime for the vision and text models the engine ships: CLIP ViT-B/32 image
//! and text towers, BGE-small, RAM++, YuNet, SFace and the MediaPipe face mesh. CPU only, no
//! dependencies.
//!
//! [`Model::load`] reads and checks the file, folds constants, fuses common operator chains and
//! packs weights for the detected CPU's matrix kernels. A [`Session`] runs it; sessions made from
//! one `Arc<Model>` share its weights and keep their own scratch buffers. Shapes are specialized per
//! distinct set of input shapes, so dynamic batch and sequence axes work without recompiling the
//! weights.

mod arena;
mod error;
pub mod gemm;
mod graph;
mod math;
pub mod onnx;
mod ops;
mod plan;
mod pool;
mod proto;
pub mod tensor;

use std::path::Path;
use std::sync::{Arc, Mutex};

pub use error::{Error, Result};
pub use graph::Port;
pub use pool::{set_threads, single_threaded, threads};
pub use tensor::{DType, Data, Tensor};

use graph::Graph;
use plan::Plan;

/// Initializers of at least this many bytes are read from the file when their weights are packed.
const LAZY_WEIGHT_BYTES: u64 = 1 << 20;

/// Plans kept per model; a dynamic sequence axis makes one per distinct length.
const PLAN_CACHE: usize = 32;

pub struct Model {
    graph: Graph,
    plans: Mutex<Vec<Arc<Plan>>>,
}

impl Model {
    pub fn load(path: impl AsRef<Path>) -> Result<Model> {
        let (model, source) = onnx::parse_model_file_lazy(path.as_ref(), LAZY_WEIGHT_BYTES)?;
        Ok(Model {
            graph: Graph::build_from(model, Some(source))?,
            plans: Mutex::new(Vec::new()),
        })
    }

    pub fn from_bytes(bytes: &[u8]) -> Result<Model> {
        let model = onnx::parse_model(bytes)?;
        Ok(Model {
            graph: Graph::build(model)?,
            plans: Mutex::new(Vec::new()),
        })
    }

    pub fn inputs(&self) -> Vec<&Port> {
        self.graph.inputs.iter().map(|(_, p)| p).collect()
    }

    pub fn outputs(&self) -> Vec<&Port> {
        self.graph.outputs.iter().map(|(_, p)| p).collect()
    }

    fn plan(&self, key: Vec<(DType, Vec<usize>)>) -> Result<Arc<Plan>> {
        let cached = |plans: &mut Vec<Arc<Plan>>| {
            let i = plans.iter().position(|p| p.key == key)?;
            let plan = plans.remove(i);
            plans.push(plan.clone());
            Some(plan)
        };
        if let Some(plan) = cached(&mut self.plans()) {
            return Ok(plan);
        }
        // Built unlocked so sessions planning other shapes, or running cached ones, do not wait on it.
        let built = Arc::new(Plan::build(&self.graph, &key)?);
        let mut plans = self.plans();
        if let Some(plan) = cached(&mut plans) {
            return Ok(plan);
        }
        if plans.len() >= PLAN_CACHE {
            plans.remove(0);
        }
        plans.push(built.clone());
        Ok(built)
    }

    fn plans(&self) -> std::sync::MutexGuard<'_, Vec<Arc<Plan>>> {
        self.plans.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }
}

pub struct Session {
    model: Arc<Model>,
    ctx: ops::Ctx,
    values: Vec<Option<Tensor>>,
}

impl Session {
    pub fn new(model: Arc<Model>) -> Self {
        Self {
            model,
            ctx: ops::Ctx::default(),
            values: Vec::new(),
        }
    }

    pub fn model(&self) -> &Arc<Model> {
        &self.model
    }

    /// Runs the model on `inputs`, given in the order of [`Model::inputs`]; returns the outputs in
    /// the order of [`Model::outputs`].
    #[inline(never)]
    pub fn run(&mut self, inputs: Vec<Tensor>) -> Result<Vec<Tensor>> {
        let key: Vec<(DType, Vec<usize>)> = inputs.iter().map(|t| (t.dtype(), t.shape.clone())).collect();
        for t in &inputs {
            error::ensure!(
                t.len() == tensor::numel(&t.shape),
                "input data does not fill shape {:?}",
                t.shape
            );
        }
        let plan = self.model.plan(key)?;
        plan.run(&self.model.graph, &mut self.ctx, &mut self.values, inputs)
    }
}
