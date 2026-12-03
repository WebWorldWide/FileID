// In-process Qwen3-VL, Qwen2.5-VL, Mistral (Pixtral) and Gemma 3 backend for `VlmServer`, built on the in-house `fileid-llm` runtime (CPU).
// Without the `own-llm` feature this is an empty type and every request goes to llama-server.

use super::vlm_server::Timings;

pub(crate) struct Served {
    pub(crate) text: String,
    pub(crate) timings: Option<Timings>,
}

#[cfg(not(feature = "own-llm"))]
pub(crate) enum OwnBackend {}

#[cfg(not(feature = "own-llm"))]
impl OwnBackend {
    pub(crate) fn start(_gguf: &std::path::Path, _mmproj: &std::path::Path, _cancel: &std::sync::Arc<std::sync::atomic::AtomicBool>) -> std::future::Ready<anyhow::Result<Option<Self>>> {
        std::future::ready(Ok(None))
    }
    pub(crate) fn serve(&self, _images: &[&std::path::Path], _prompt: &str, _max_tokens: u32, _cancelled: impl Fn() -> bool + Send + Sync + 'static, _host: std::sync::Arc<crate::resource_scheduler::Lease>) -> std::future::Ready<anyhow::Result<Option<Served>>> {
        match *self {}
    }
    pub(crate) fn fallback(&self, _cancel: &std::sync::Arc<std::sync::atomic::AtomicBool>) -> std::future::Ready<anyhow::Result<&super::vlm_server::VlmServer>> {
        match *self {}
    }
    pub(crate) fn shutdown(self) -> std::future::Ready<anyhow::Result<()>> {
        match self {}
    }
}

#[cfg(feature = "own-llm")]
pub(crate) use enabled::OwnBackend;

#[cfg(feature = "own-llm")]
mod enabled {
    use std::io::Cursor;
    use std::path::{Path, PathBuf};
    use std::sync::atomic::AtomicBool;
    use std::sync::{Arc, Mutex};
    use std::time::Instant;

    use anyhow::{anyhow, Context, Result};
    use fileid_llm::vision::RgbImage;
    use fileid_llm::runtime::Runtime;
    use fileid_llm::vlm::{ImagePlacement, VlmOptions};
    use fileid_llm::LlmError;

    use super::super::native_admission::{reserve_host, HostAdmissionError};
    use super::super::vlm_server::{is_wav, read_image_bounded_sync, Timings, VlmServer};
    use super::Served;
    use crate::resource_scheduler::{Demand, Lease, ResourceScheduler};

    const MAX_IMAGE_BYTES: u64 = 64 * 1024 * 1024;

    pub(crate) struct OwnBackend {
        vlm: Arc<Mutex<Runtime>>,
        gguf: PathBuf,
        mmproj: PathBuf,
        fallback: tokio::sync::OnceCell<Box<VlmServer>>,
        _memory: Arc<Lease>,
    }

    fn threads() -> usize {
        std::env::var("FILEID_OWN_LLM_THREADS").ok().and_then(|v| v.parse().ok()).filter(|n| (1..=64).contains(n)).unwrap_or_else(|| {
            std::thread::available_parallelism().map_or(4, |n| n.get().saturating_sub(2).clamp(1, 8))
        })
    }

    /// Windows and Linux try the system Vulkan loader first; the Mac keeps MLX for its GPU. `FILEID_OWN_LLM_VULKAN=0` forces the CPU.
    fn vulkan_wanted() -> bool {
        !cfg!(target_os = "macos") && std::env::var_os("FILEID_OWN_LLM_VULKAN").is_none_or(|v| v != "0")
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
            tokio::task::spawn_blocking(move || {
                let flag = |name: &str| std::env::var_os(name).is_some_and(|v| v == "1");
                let defaults = VlmOptions::default();
                let llama_attention = !flag("FILEID_OWN_LLM_FAST_ATTENTION") && (flag("FILEID_OWN_LLM_LLAMA_ATTENTION") || defaults.llama_attention);
                let load = |vulkan: bool| Runtime::load(&gguf, &mmproj, VlmOptions { threads: threads(), llama_attention, vulkan, ..defaults });
                let gpu = match vulkan_wanted().then(|| load(true)) {
                    Some(Ok(vlm)) => Some(vlm),
                    Some(Err(error)) => { tracing::info!(%error, "[OWN-LLM] Vulkan unavailable for this model, using the CPU"); None }
                    None => None,
                };
                let vlm = match gpu { Some(vlm) => vlm, None => load(false).map_err(|error| anyhow!("load model in-process: {error}"))? };
                Ok(Some(Self { vlm: Arc::new(Mutex::new(vlm)), gguf, mmproj, fallback: tokio::sync::OnceCell::new(), _memory: memory }))
            }).await.context("join in-process model load")?
        }

        /// `None` when this request needs llama-server: audio, or bytes this decoder cannot read.
        pub(crate) async fn serve(&self, images: &[&Path], prompt: &str, max_tokens: u32, cancelled: impl Fn() -> bool + Send + Sync + 'static, host: Arc<Lease>) -> Result<Option<Served>> {
            let images: Vec<PathBuf> = images.iter().map(|path| path.to_path_buf()).collect();
            let prompt = prompt.to_owned();
            let vlm = self.vlm.clone();
            tokio::task::spawn_blocking(move || {
                let _host = host;
                let mut pictures = Vec::with_capacity(images.len());
                for path in &images {
                    let bytes = read_image_bounded_sync(path, MAX_IMAGE_BYTES)?;
                    if bytes.is_empty() || is_wav(&bytes) { return Ok(None); }
                    match decode_rgb(&bytes) { Some(picture) => pictures.push(picture), None => return Ok(None) }
                }
                let mut vlm = vlm.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
                vlm.set_cancel(Some(Box::new(cancelled)));
                let started = Instant::now();
                let result = match pictures.as_slice() {
                    [] => vlm.chat(&prompt, max_tokens as usize),
                    [picture] => vlm.describe(picture, &prompt, max_tokens as usize, ImagePlacement::AfterText),
                    many => vlm.describe_many(many, &prompt, max_tokens as usize, ImagePlacement::AfterText),
                };
                vlm.set_cancel(None);
                let description = match result {
                    Ok(description) => description,
                    Err(LlmError::Cancelled) => return Err(HostAdmissionError(anyhow!("Native request cancelled")).into()),
                    Err(error) => return Err(anyhow!("in-process model request: {error}")),
                };
                let t = &description.timings;
                let prompt_seconds = (t.encode_seconds + t.prefill_seconds).max(f64::EPSILON);
                let timings = Timings {
                    prompt_tokens: description.prompt_tokens as u64,
                    prompt_per_second: description.prompt_tokens as f64 / prompt_seconds,
                    predicted_tokens: description.ids.len() as u64,
                    predicted_per_second: description.ids.len() as f64 / t.decode_seconds.max(f64::EPSILON),
                };
                tracing::debug!(elapsed_ms = started.elapsed().as_millis() as u64, "[OWN-LLM] request served");
                Ok(Some(Served { text: description.text.trim().to_string(), timings: Some(timings) }))
            }).await.context("join in-process request")?
        }

        /// llama-server for the requests above, started on first use with the same model files.
        pub(crate) async fn fallback(&self, cancel: &Arc<AtomicBool>) -> Result<&VlmServer> {
            self.fallback.get_or_try_init(|| async { VlmServer::start_llama_server(&self.gguf, &self.mmproj, cancel, None).await.map(Box::new) }).await.map(|server| &**server)
        }

        pub(crate) async fn shutdown(self) -> Result<()> {
            match self.fallback.into_inner() { Some(server) => Box::pin(server.shutdown()).await, None => Ok(()) }
        }
    }

    fn decode_rgb(bytes: &[u8]) -> Option<RgbImage> {
        let decoded = image::ImageReader::new(Cursor::new(bytes)).with_guessed_format().ok()?.decode().ok()?.to_rgb8();
        let (width, height) = decoded.dimensions();
        RgbImage::new(width as usize, height as usize, decoded.into_raw()).ok()
    }
}

#[cfg(all(test, feature = "own-llm"))]
#[path = "own_llm_tests.rs"]
mod tests;
