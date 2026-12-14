// ML inference models. ONNX models run on fileid-nn (CPU); VLMs run in a llama.cpp subprocess (Windows/Linux) or MLX
// (macOS). Loading is fail-soft: a missing model's load returns Err and the pipeline's `load_optional` degrades that
// stage to a no-op.

#[cfg(feature = "ml")]
pub mod bge_text;
#[cfg(feature = "model-catalog")]
pub mod catalog;
pub(crate) mod resident_model;
pub mod launch_tuning;
pub mod license;
pub mod manifest;
pub mod mlx;
pub mod benchmark;
#[cfg(feature = "ml")]
pub mod clip_text;
pub mod clip_space;
pub mod clip_tokenizer;
#[cfg(test)]
mod golden;
#[cfg(all(test, feature = "ml"))]
mod nn_parity_tests;
#[cfg(test)]
mod test_support;
pub mod idle;
#[cfg(feature = "ml")]
pub mod inference;
#[cfg(feature = "ml")]
pub mod mobileclip;
#[cfg(feature = "ml")]
pub mod ram_plus;
#[cfg(feature = "ml")]
pub mod ram_plus_batch;
pub mod registry;
pub mod required;
pub mod runtime;
#[cfg(feature = "ml")]
pub mod scene_vocab;
pub mod search_strength;
pub mod face_align;
pub mod face_grouping;
pub mod face_landmark_match;
pub mod face_geometry;
#[cfg(feature = "ml")]
pub mod face_mesh;
#[cfg(feature = "ml")]
pub mod sface;
#[cfg(feature = "ml")]
pub mod yunet;
pub mod vlm;
#[cfg(feature = "http")]
pub mod vlm_server;
#[cfg(feature = "http")]
pub(crate) mod own_llm;
pub(crate) mod native_process;
pub(crate) mod native_admission;
pub(crate) mod native_probe;
pub(crate) mod native_runtime;
pub(crate) mod model_provenance;
pub(crate) mod model_job;
pub(crate) mod runtime_cache;
#[cfg(feature = "http")]
pub(crate) mod resident_service;
pub mod weights;
pub mod wordpiece_tokenizer;

pub use clip_tokenizer::ClipTokenizer;

#[cfg(any(feature = "model-catalog", target_os = "macos"))]
pub(crate) fn inflate_embedded(blob: &[u8]) -> String {
    let (len_bytes, payload) = blob.split_at(4);
    let expected = u32::from_le_bytes(len_bytes.try_into().expect("4-byte embedded length prefix")) as usize;
    let (bytes, finished) = fileid_zip::inflate(payload, expected).expect("embedded model catalog deflate stream is valid");
    assert!(finished && bytes.len() == expected, "embedded model catalog length mismatch");
    String::from_utf8(bytes).expect("embedded model catalog is valid UTF-8")
}

/// The first idle session starting at `preferred`; the caller waits on its preferred one only when all are busy
/// (indexing by worker number alone queued two workers on one session while another sat idle).
pub fn checkout<T>(pool: &[crate::util::sync::Mutex<T>], preferred: usize) -> crate::util::sync::MutexGuard<'_, T> {
    let start = preferred % pool.len();
    (0..pool.len())
        .find_map(|offset| pool[(start + offset) % pool.len()].try_lock())
        .unwrap_or_else(|| pool[start].lock())
}

#[cfg(test)]
mod pool_tests {
    use super::checkout;
    use crate::util::sync::Mutex;

    #[test]
    fn checkout_takes_an_idle_session_before_waiting_on_a_busy_one() {
        let pool: Vec<Mutex<usize>> = (0..3).map(Mutex::new).collect();
        assert_eq!(*checkout(&pool, 1), 1, "the preferred session when it is free");
        assert_eq!(*checkout(&pool, 7), 1, "the preference wraps around the pool");
        let busy = pool[1].lock();
        assert_eq!(*checkout(&pool, 1), 2, "the next idle session instead of queueing");
        let also_busy = pool[2].lock();
        assert_eq!(*checkout(&pool, 1), 0);
        let first = checkout(&pool, 1);
        assert!(pool.iter().all(|session| session.try_lock().is_none()), "three holders, three sessions");
        drop((busy, also_busy, first));

        let held: Vec<_> = pool.iter().map(Mutex::lock).collect();
        std::thread::scope(|scope| {
            let waiter = scope.spawn(|| *checkout(&pool, 2));
            std::thread::sleep(std::time::Duration::from_millis(30));
            assert!(!waiter.is_finished());
            drop(held);
            assert_eq!(waiter.join().unwrap(), 2);
        });
    }
}
pub use native_runtime::llama_server_available;
