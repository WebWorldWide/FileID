// In-process Qwen3-VL, Qwen2.5-VL, Mistral (Pixtral) and Gemma 3 backend for `VlmServer`, built on the in-house `fileid-llm` runtime (CPU).
// Without the `own-llm` feature this is an empty type and every request goes to llama-server.

#[cfg(not(feature = "own-llm"))]
use crate::util::error::Result;
use super::vlm_server::Timings;

pub(crate) struct Served {
    pub(crate) text: String,
    pub(crate) timings: Option<Timings>,
}

#[cfg(not(feature = "own-llm"))]
pub(crate) enum OwnBackend {}

#[cfg(not(feature = "own-llm"))]
impl OwnBackend {
    pub(crate) fn start(_gguf: &std::path::Path, _mmproj: &std::path::Path, _cancel: &std::sync::Arc<std::sync::atomic::AtomicBool>) -> std::future::Ready<Result<Option<Self>>> {
        std::future::ready(Ok(None))
    }
    pub(crate) fn serve(&self, _images: &[&std::path::Path], _prompt: &str, _max_tokens: u32, _cancelled: impl Fn() -> bool + Send + Sync + 'static, _host: std::sync::Arc<crate::resource_scheduler::Lease>) -> std::future::Ready<Result<Option<Served>>> {
        match *self {}
    }
    pub(crate) fn fallback(&self, _cancel: &std::sync::Arc<std::sync::atomic::AtomicBool>) -> std::future::Ready<Result<&super::vlm_server::VlmServer>> {
        match *self {}
    }
    pub(crate) fn shutdown(self) -> std::future::Ready<Result<()>> {
        match self {}
    }
}

#[cfg(feature = "own-llm")]
pub(crate) use enabled::OwnBackend;

#[cfg(feature = "own-llm")]
mod enabled {
    use std::collections::{HashMap, VecDeque};
    use std::path::{Path, PathBuf};
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{mpsc, Arc};
    use std::time::Instant;

    use crate::util::error::{format_err, Context, Result};
    use fileid_llm::batch::{Batch, CancelCheck, DescribeRequest};
    use fileid_llm::runtime::Runtime;
    use fileid_llm::vision::RgbImage;
    use fileid_llm::vlm::{Description, ImagePlacement, VlmOptions};
    use fileid_llm::LlmError;
    use fileid_rt::sync::oneshot;

    use super::super::native_admission::{reserve_host, HostAdmissionError};
    use super::super::vlm_server::{is_wav, read_image_bounded_sync, Timings, VlmServer};
    use super::Served;
    use crate::resource_scheduler::{Demand, Lease, ResourceScheduler};

    const MAX_IMAGE_BYTES: u64 = 64 * 1024 * 1024;
    /// Positions of cache each batched sequence is budgeted for: a description prompt with one image and its answer.
    const SEQUENCE_POSITIONS: usize = 2048;
    const MAX_BATCH: usize = 4;

    type Reply = oneshot::Sender<std::result::Result<Description, LlmError>>;

    /// A request for the model thread. Single-image descriptions decode together; chat and several images run whole between steps.
    enum Job {
        Describe { image: RgbImage, prompt: String, max_tokens: usize, cancelled: CancelCheck, reply: Reply },
        Whole { images: Vec<RgbImage>, prompt: String, max_tokens: usize, cancelled: CancelCheck, reply: Reply },
    }

    pub(crate) struct OwnBackend {
        jobs: mpsc::Sender<Job>,
        worker: std::thread::JoinHandle<()>,
        gguf: PathBuf,
        mmproj: PathBuf,
        fallback: fileid_rt::sync::OnceCell<Box<VlmServer>>,
    }

    fn threads() -> usize {
        std::env::var("FILEID_OWN_LLM_THREADS").ok().and_then(|v| v.parse().ok()).filter(|n| (1..=64).contains(n)).unwrap_or_else(|| {
            std::thread::available_parallelism().map_or(4, |n| n.get().saturating_sub(2).clamp(1, 8))
        })
    }

    /// Windows and Linux try the system Vulkan loader first; the Mac keeps MLX for its GPU. `FILEID_OWN_LLM_VULKAN=0` forces the CPU.
    fn vulkan_wanted() -> bool {
        !cfg!(target_os = "macos") && !crate::models::runtime::user_forced_cpu()
            && std::env::var_os("FILEID_OWN_LLM_VULKAN").is_none_or(|v| v != "0")
    }

    /// Concurrent descriptions that decode together: `FILEID_OWN_LLM_BATCH`, else as many sequences as free memory (less 2 GB) holds, at most four.
    pub(super) fn batch_limit(kv_bytes_per_token: usize, available_mb: u64, wanted: Option<&str>) -> usize {
        if let Some(n) = wanted.and_then(|v| v.parse::<usize>().ok()).filter(|n| (1..=16).contains(n)) { return n; }
        let per_sequence_mb = (kv_bytes_per_token * SEQUENCE_POSITIONS).div_ceil(1 << 20).max(1) as u64;
        (available_mb.saturating_sub(2048) / per_sequence_mb).clamp(1, MAX_BATCH as u64) as usize
    }

    impl OwnBackend {
        /// `None` when the model is not one `fileid-llm` can run, so the caller starts llama-server instead.
        pub(crate) async fn start(gguf: &Path, mmproj: &Path, cancel: &Arc<AtomicBool>) -> Result<Option<Self>> {
            if !Runtime::supports(gguf) { return Ok(None); }
            crate::pipeline::scan_models::release_for_other_models();
            let memory_mb = crate::util::model_memory::require_model_headroom(gguf, mmproj).await.map_err(HostAdmissionError)?;
            let memory = reserve_host(ResourceScheduler::shared(), Demand { memory_mb, cpu: 1, io: 1 }, cancel.clone()).await?;
            memory.retain_memory();
            let (gguf, mmproj) = (gguf.to_path_buf(), mmproj.to_path_buf());
            fileid_rt::task::spawn_blocking(move || {
                let flag = |name: &str| std::env::var_os(name).is_some_and(|v| v == "1");
                let defaults = VlmOptions::default();
                let llama_attention = !flag("FILEID_OWN_LLM_FAST_ATTENTION") && (flag("FILEID_OWN_LLM_LLAMA_ATTENTION") || defaults.llama_attention);
                let load = |vulkan: bool| Runtime::load(&gguf, &mmproj, VlmOptions { threads: threads(), llama_attention, vulkan, ..defaults });
                let gpu = match vulkan_wanted().then(|| load(true)) {
                    Some(Ok(vlm)) => Some(vlm),
                    Some(Err(error)) => { fileid_log::info!(%error, "[OWN-LLM] Vulkan unavailable for this model, using the CPU"); None }
                    None => None,
                };
                let vlm = match gpu { Some(vlm) => vlm, None => load(false).map_err(|error| format_err!("load model in-process: {error}"))? };
                let limit = if vlm.supports_batch() { batch_limit(vlm.kv_bytes_per_token(), crate::platform::available_memory_mb(), std::env::var("FILEID_OWN_LLM_BATCH").ok().as_deref()) } else { 1 };
                fileid_log::info!(limit, "[OWN-LLM] concurrent descriptions decode together");
                let (jobs, queue) = mpsc::channel();
                let worker = std::thread::Builder::new().name("fileid-own-llm".into()).spawn(move || work(vlm, queue, limit, memory)).context("start the in-process model thread")?;
                Ok(Some(Self { jobs, worker, gguf, mmproj, fallback: fileid_rt::sync::OnceCell::new() }))
            }).await.context("join in-process model load")?
        }

        /// `None` when this request needs llama-server: audio, or bytes this decoder cannot read.
        pub(crate) async fn serve(&self, images: &[&Path], prompt: &str, max_tokens: u32, cancelled: impl Fn() -> bool + Send + Sync + 'static, host: Arc<Lease>) -> Result<Option<Served>> {
            let images: Vec<PathBuf> = images.iter().map(|path| path.to_path_buf()).collect();
            let pictures = fileid_rt::task::spawn_blocking(move || -> Result<Option<Vec<RgbImage>>> {
                let mut pictures = Vec::with_capacity(images.len());
                for path in &images {
                    let bytes = read_image_bounded_sync(path, MAX_IMAGE_BYTES)?;
                    if bytes.is_empty() || is_wav(&bytes) { return Ok(None); }
                    match decode_rgb(&bytes) { Some(picture) => pictures.push(picture), None => return Ok(None) }
                }
                Ok(Some(pictures))
            }).await.context("join image decode")??;
            let Some(mut pictures) = pictures else { return Ok(None) };
            let _host = host;
            let abandoned = Arc::new(AtomicBool::new(false));
            let _abandon_on_drop = Abandon(abandoned.clone());
            let cancelled: CancelCheck = Arc::new(move || abandoned.load(Ordering::Relaxed) || cancelled());
            let (reply, answer) = oneshot::channel();
            let (prompt, max_tokens) = (prompt.to_owned(), max_tokens as usize);
            let job = if pictures.len() == 1 {
                Job::Describe { image: pictures.remove(0), prompt, max_tokens, cancelled, reply }
            } else {
                Job::Whole { images: pictures, prompt, max_tokens, cancelled, reply }
            };
            if self.jobs.send(job).is_err() { return Err(format_err!("in-process model has stopped")); }
            let started = Instant::now();
            let description = match answer.await {
                Ok(Ok(description)) => description,
                Ok(Err(LlmError::Cancelled)) => return Err(HostAdmissionError(format_err!("Native request cancelled")).into()),
                Ok(Err(error)) => return Err(format_err!("in-process model request: {error}")),
                Err(_) => return Err(format_err!("in-process model stopped during the request")),
            };
            let t = &description.timings;
            let prompt_seconds = (t.encode_seconds + t.prefill_seconds).max(f64::EPSILON);
            let timings = Timings {
                prompt_tokens: description.prompt_tokens as u64,
                prompt_per_second: description.prompt_tokens as f64 / prompt_seconds,
                predicted_tokens: description.ids.len() as u64,
                predicted_per_second: description.ids.len() as f64 / t.decode_seconds.max(f64::EPSILON),
            };
            fileid_log::debug!(elapsed_ms = started.elapsed().as_millis() as u64, cached_tokens = description.cached_tokens, "[OWN-LLM] request served");
            Ok(Some(Served { text: description.text.trim().to_string(), timings: Some(timings) }))
        }

        /// llama-server for the requests above, started on first use with the same model files.
        pub(crate) async fn fallback(&self, cancel: &Arc<AtomicBool>) -> Result<&VlmServer> {
            self.fallback.get_or_try_init(|| async { VlmServer::start_llama_server(&self.gguf, &self.mmproj, cancel, None).await.map(Box::new) }).await.map(|server| &**server)
        }

        pub(crate) async fn shutdown(self) -> Result<()> {
            let Self { jobs, worker, fallback, .. } = self;
            drop(jobs);
            fileid_rt::task::spawn_blocking(move || worker.join()).await.context("join in-process model thread")?.map_err(|_| format_err!("in-process model thread panicked"))?;
            match fallback.into_inner() { Some(server) => Box::pin(server.shutdown()).await, None => Ok(()) }
        }
    }

    /// Marks a request abandoned when its caller stops waiting, so the model thread drops it at the next step.
    struct Abandon(Arc<AtomicBool>);

    impl Drop for Abandon {
        fn drop(&mut self) {
            self.0.store(true, Ordering::Relaxed);
        }
    }

    fn as_box(cancelled: &CancelCheck) -> Box<dyn Fn() -> bool + Send> {
        let check = cancelled.clone();
        Box::new(move || check())
    }

    /// The model thread: admits waiting descriptions while fewer than `limit` decode, runs other requests whole, and steps
    /// the batch until every caller has its answer. Holds the memory lease until the model is dropped.
    fn work(mut runtime: Runtime, jobs: mpsc::Receiver<Job>, limit: usize, _memory: Arc<Lease>) {
        let mut batch: Batch<u64> = Batch::default();
        let mut replies: HashMap<u64, Reply> = HashMap::new();
        let mut waiting: VecDeque<Job> = VecDeque::new();
        let mut next_key = 0u64;
        loop {
            if batch.is_empty() && waiting.is_empty() {
                match jobs.recv() {
                    Ok(job) => waiting.push_back(job),
                    Err(_) => return,
                }
            }
            waiting.extend(jobs.try_iter());
            let mut held = VecDeque::new();
            while let Some(job) = waiting.pop_front() {
                match job {
                    Job::Whole { images, prompt, max_tokens, cancelled, reply } => {
                        runtime.set_cancel(Some(as_box(&cancelled)));
                        let result = if images.is_empty() { runtime.chat(&prompt, max_tokens) } else { runtime.describe_many(&images, &prompt, max_tokens, ImagePlacement::AfterText) };
                        runtime.set_cancel(None);
                        let _ = reply.send(result);
                    }
                    job @ Job::Describe { .. } if batch.len() >= limit => held.push_back(job),
                    Job::Describe { image, prompt, max_tokens, cancelled, reply } => {
                        let key = next_key;
                        next_key += 1;
                        let request = DescribeRequest { image, prompt, max_tokens, placement: ImagePlacement::AfterText, cancelled: Some(cancelled) };
                        match runtime.admit(&mut batch, key, request) {
                            Ok(None) => { replies.insert(key, reply); }
                            Ok(Some(description)) => { let _ = reply.send(Ok(description)); }
                            Err(error) => { let _ = reply.send(Err(error)); }
                        }
                    }
                }
                waiting.extend(jobs.try_iter());
            }
            waiting = held;
            for (key, result) in runtime.step(&mut batch) {
                if let Some(reply) = replies.remove(&key) { let _ = reply.send(result); }
            }
        }
    }

    fn decode_rgb(bytes: &[u8]) -> Option<RgbImage> {
        let decoded = fileid_image::decode(bytes, &fileid_image::Limits::default()).ok()?;
        let (width, height) = decoded.dimensions();
        RgbImage::new(width as usize, height as usize, decoded.into_rgb()).ok()
    }
}

#[cfg(all(test, feature = "own-llm"))]
#[path = "own_llm_tests.rs"]
mod tests;
