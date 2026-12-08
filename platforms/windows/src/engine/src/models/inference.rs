//! The inference seam every ONNX wrapper runs through (fileid-nn, the in-house CPU runtime, the same on every
//! platform). Sessions loaded from the same file share one compiled model; each owns only its scratch buffers.

use std::collections::HashMap;
use std::ops::{Index, IndexMut};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Weak};

use anyhow::{Context, Result};

pub use super::runtime::NN_CPU;

const MAX_DEFAULT_MATMUL_THREADS: usize = 16;

/// `FILEID_NN_THREADS` (or the older `FILEID_TRACT_THREADS`) when set (`1` = single-threaded), else the performance
/// cores, capped at the CPUs this process may use (cgroup quotas included) and 16. Applied once before the first load
/// so every entry point runs the same configuration.
pub fn matmul_threads() -> usize {
    static THREADS: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    *THREADS.get_or_init(|| {
        let threads = ["FILEID_NN_THREADS", "FILEID_TRACT_THREADS"]
            .iter()
            .find_map(|name| std::env::var(name).ok().and_then(|value| value.trim().parse::<usize>().ok()))
            .unwrap_or_else(|| {
                let allowed = std::thread::available_parallelism().map_or(usize::MAX, usize::from);
                crate::platform::performance_core_count().min(allowed).min(MAX_DEFAULT_MATMUL_THREADS)
            })
            .max(1);
        fileid_nn::set_threads(threads)
    })
}

/// Runs `f` with this thread's model runs kept on the calling thread, for callers that already fill the cores.
pub fn single_threaded<R>(f: impl FnOnce() -> R) -> R {
    fileid_nn::single_threaded(f)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Dim {
    Fixed(usize),
    Symbol(&'static str),
    Batch,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Dtype {
    F32,
    I64,
}

/// `name` is the ONNX input name; `None` means a single-input model.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InputSpec {
    pub name: Option<&'static str>,
    pub dtype: Dtype,
    pub dims: Vec<Dim>,
}

impl InputSpec {
    pub fn f32(dims: &[Dim]) -> Self {
        Self { name: None, dtype: Dtype::F32, dims: dims.to_vec() }
    }

    pub fn i64(dims: &[Dim]) -> Self {
        Self { name: None, dtype: Dtype::I64, dims: dims.to_vec() }
    }

    pub fn named(name: &'static str, dtype: Dtype, dims: &[Dim]) -> Self {
        Self { name: Some(name), dtype, dims: dims.to_vec() }
    }
}

/// A dense row-major array of rank `R`, the input tensors the wrappers fill.
#[derive(Debug, Clone, PartialEq)]
pub struct Array<T, const R: usize> {
    shape: [usize; R],
    data: Vec<T>,
}

pub type Array2<T> = Array<T, 2>;
pub type Array4<T> = Array<T, 4>;

impl<T: Copy + Default, const R: usize> Array<T, R> {
    pub fn zeros(shape: [usize; R]) -> Self {
        Self { shape, data: vec![T::default(); shape.iter().product()] }
    }

    pub fn from_shape_vec(shape: [usize; R], data: Vec<T>) -> Result<Self> {
        anyhow::ensure!(shape.iter().product::<usize>() == data.len(), "{} values do not fill shape {shape:?}", data.len());
        Ok(Self { shape, data })
    }

    pub fn shape(&self) -> [usize; R] {
        self.shape
    }

    pub fn as_slice(&self) -> &[T] {
        &self.data
    }

    pub fn as_slice_mut(&mut self) -> &mut [T] {
        &mut self.data
    }

    fn offset(&self, index: [usize; R]) -> usize {
        let mut offset = 0;
        for (axis, (i, n)) in index.iter().zip(self.shape).enumerate() {
            assert!(*i < n, "index {index:?} out of bounds for shape {:?} on axis {axis}", self.shape);
            offset = offset * n + i;
        }
        offset
    }
}

impl<T: Copy + Default, const R: usize> Index<[usize; R]> for Array<T, R> {
    type Output = T;

    fn index(&self, index: [usize; R]) -> &T {
        &self.data[self.offset(index)]
    }
}

impl<T: Copy + Default, const R: usize> IndexMut<[usize; R]> for Array<T, R> {
    fn index_mut(&mut self, index: [usize; R]) -> &mut T {
        let offset = self.offset(index);
        &mut self.data[offset]
    }
}

pub struct Input(fileid_nn::Tensor);

impl<const R: usize> From<Array<f32, R>> for Input {
    fn from(array: Array<f32, R>) -> Self {
        Self(fileid_nn::Tensor::f32(array.shape.to_vec(), array.data))
    }
}

impl<const R: usize> From<Array<i64, R>> for Input {
    fn from(array: Array<i64, R>) -> Self {
        Self(fileid_nn::Tensor::i64(array.shape.to_vec(), array.data))
    }
}

pub struct Output {
    pub name: String,
    pub shape: Vec<usize>,
    pub data: Vec<f32>,
}

struct CompiledModel {
    model: Arc<fileid_nn::Model>,
    input_names: Vec<String>,
    output_names: Vec<String>,
    first_input_shape: Vec<i64>,
}

pub struct InferenceSession {
    model: Arc<CompiledModel>,
    session: fileid_nn::Session,
}

type CacheKey = (PathBuf, u64, Option<std::time::SystemTime>, String);

static COMPILED: crate::util::sync::Mutex<Option<HashMap<CacheKey, Arc<crate::util::sync::Mutex<Weak<CompiledModel>>>>>> =
    crate::util::sync::Mutex::new(None);

impl InferenceSession {
    pub fn load(label: &str, path: &Path, specs: &[InputSpec]) -> Result<Self> {
        matmul_threads();
        let metadata = std::fs::metadata(path).with_context(|| format!("{label} weights {}", path.display()))?;
        let key = (path.to_path_buf(), metadata.len(), metadata.modified().ok(), format!("{specs:?}"));
        let slot = {
            let mut cache = COMPILED.lock();
            let cache = cache.get_or_insert_with(HashMap::new);
            cache.retain(|_, slot| Arc::strong_count(slot) > 1 || slot.lock().strong_count() > 0);
            cache.entry(key).or_default().clone()
        };
        let mut held = slot.lock();
        let model = match held.upgrade() {
            Some(model) => model,
            None => {
                let started = std::time::Instant::now();
                let model = Arc::new(compile(path, specs).with_context(|| format!("model load ({label})"))?);
                fileid_log::info!(model = label, backend = NN_CPU, load_ms = started.elapsed().as_millis() as u64, "model compiled");
                *held = Arc::downgrade(&model);
                model
            }
        };
        drop(held);
        let session = fileid_nn::Session::new(model.model.clone());
        Ok(Self { model, session })
    }

    /// Whether both sessions run one loaded copy of the weights.
    #[cfg(test)]
    pub fn shares_weights_with(&self, other: &InferenceSession) -> bool {
        Arc::ptr_eq(&self.model, &other.model)
    }

    /// Live sessions running this session's loaded model, itself included.
    pub fn sessions_of_model(&self) -> usize {
        Arc::strong_count(&self.model)
    }

    pub fn input_names(&self) -> &[String] {
        &self.model.input_names
    }

    pub fn output_names(&self) -> &[String] {
        &self.model.output_names
    }

    pub fn first_input_shape(&self) -> Vec<i64> {
        self.model.first_input_shape.clone()
    }

    pub fn run(&mut self, mut inputs: Vec<(&str, Input)>) -> Result<Vec<Output>> {
        let mut tensors = Vec::with_capacity(self.model.input_names.len());
        for name in &self.model.input_names {
            let position = inputs
                .iter()
                .position(|(given, _)| given == name)
                .with_context(|| format!("no tensor supplied for ONNX input {name:?}"))?;
            tensors.push(inputs.swap_remove(position).1 .0);
        }
        let outputs = self.session.run(tensors)?;
        Ok(outputs
            .into_iter()
            .zip(&self.model.output_names)
            .map(|(tensor, name)| Output { name: name.clone(), shape: tensor.shape.clone(), data: tensor.to_f32_vec() })
            .collect())
    }
}

pub fn load_session(label: &str, path: &Path, specs: &[InputSpec]) -> Result<(InferenceSession, String)> {
    let session = InferenceSession::load(label, path, specs)?;
    let input_name = session.input_names().first().with_context(|| format!("{label} ONNX has no inputs"))?.clone();
    Ok((session, input_name))
}

/// Loads the model and checks every input against its contract; shapes are specialized per run, so `Symbol` and
/// `Batch` axes accept any size.
fn compile(path: &Path, specs: &[InputSpec]) -> Result<CompiledModel> {
    let model = Arc::new(fileid_nn::Model::load(path)?);
    let ports = model.inputs();
    let mut input_names = Vec::with_capacity(ports.len());
    let mut first_input_shape = Vec::new();
    for (index, port) in ports.iter().enumerate() {
        let name = port.name.clone();
        let spec = specs
            .iter()
            .find(|spec| spec.name == Some(name.as_str()))
            .or_else(|| specs.iter().find(|spec| spec.name.is_none()).filter(|_| ports.len() == 1))
            .with_context(|| format!("no input contract for ONNX input {name:?}"))?;
        anyhow::ensure!(
            port.dims.is_empty() || port.dims.len() == spec.dims.len(),
            "ONNX input {name:?} has rank {}, expected {}",
            port.dims.len(),
            spec.dims.len()
        );
        let dtype = match spec.dtype {
            Dtype::F32 => fileid_nn::DType::F32,
            Dtype::I64 => fileid_nn::DType::I64,
        };
        anyhow::ensure!(port.dtype == dtype, "ONNX input {name:?} is {:?}, expected {dtype:?}", port.dtype);
        let declared = |axis: usize| port.dims.get(axis).copied().flatten();
        for (axis, dim) in spec.dims.iter().enumerate() {
            if let (Dim::Fixed(size), Some(model_size)) = (dim, declared(axis)) {
                anyhow::ensure!(*size == model_size, "ONNX input {name:?} axis {axis} is {model_size}, expected {size}");
            }
        }
        if index == 0 {
            first_input_shape = spec
                .dims
                .iter()
                .enumerate()
                .map(|(axis, dim)| match dim {
                    Dim::Fixed(size) => *size as i64,
                    Dim::Batch => declared(axis).map_or(-1, |size| size as i64),
                    Dim::Symbol(_) => -1,
                })
                .collect();
        }
        input_names.push(name);
    }
    let output_names = model.outputs().iter().map(|port| port.name.clone()).collect();
    Ok(CompiledModel { model, input_names, output_names, first_input_shape })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_missing_file_is_a_load_error_not_a_panic() {
        let error = InferenceSession::load("test", Path::new("/nonexistent/model.onnx"), &[InputSpec::f32(&[Dim::Fixed(1)])]).err().unwrap();
        assert!(format!("{error:#}").contains("test weights"));
    }

    #[test]
    fn a_corrupt_file_is_a_load_error_not_a_panic() {
        let dir = std::env::temp_dir().join(format!("fileid-inference-corrupt-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("model.onnx");
        std::fs::write(&path, [0x3a, 0xff, 0xff, 0xff, 0x0f, 1, 2, 3]).unwrap();
        let error = InferenceSession::load("corrupt", &path, &[InputSpec::f32(&[Dim::Fixed(1)])]).err().unwrap();
        assert!(format!("{error:#}").contains("model load (corrupt)"));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn arrays_index_row_major() {
        let mut array = Array4::<f32>::zeros([1, 2, 3, 4]);
        array[[0, 1, 2, 3]] = 7.0;
        assert_eq!(array.as_slice()[23], 7.0);
        assert_eq!(array.shape(), [1, 2, 3, 4]);
        assert!(Array2::<i64>::from_shape_vec([2, 2], vec![1, 2, 3]).is_err());
    }
}
