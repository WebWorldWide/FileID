use crate::util::error::{bail, format_err, Result};
use std::path::{Path, PathBuf};

/// A load refused for memory alone: another, smaller model may still run.
#[derive(Debug)]
pub(crate) struct MemoryShortfall(pub String);

impl std::fmt::Display for MemoryShortfall {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for MemoryShortfall {}

/// True when `error`, or anything it wraps (admission wrappers keep the cause as their source), is a memory shortfall.
pub(crate) fn is_memory_shortfall(error: &crate::util::error::Error) -> bool {
    error.chain().any(|cause| cause.is::<MemoryShortfall>())
}

pub(crate) fn reserve_mb(total_mb: u64) -> u64 {
    (total_mb / 4).clamp(2048, 8192)
}

fn free_floor_mb(total_mb: u64) -> u64 {
    (total_mb / 16).clamp(512, 2048)
}

fn gb(mb: u64) -> String {
    format!("{:.1} GB", mb as f64 / 1024.0)
}

/// The machine could ever run this model: it fits the installed memory after the system reserve, whatever is free now.
pub fn fits_budget(total_mb: u64, requested_mb: u64) -> bool {
    requested_mb > 0 && total_mb > reserve_mb(total_mb) && requested_mb <= total_mb - reserve_mb(total_mb)
}

/// The machine can load this model this moment: `rejection` finds nothing to object to.
pub fn fits_now(total_mb: u64, available_mb: u64, requested_mb: u64) -> bool {
    rejection(total_mb, available_mb, requested_mb).is_none()
}

pub(crate) fn rejection(total_mb: u64, available_mb: u64, requested_mb: u64) -> Option<String> {
    if total_mb == 0 || available_mb == 0 || requested_mb == 0 { return Some("Memory availability could not be established. Retry after checking system resources.".into()); }
    if !fits_budget(total_mb, requested_mb) {
        return Some(format!("This model needs about {} and this machine has {} after reserving space for the system and app. Choose a smaller model.", gb(requested_mb), gb(total_mb.saturating_sub(reserve_mb(total_mb)))));
    }
    let free_floor = free_floor_mb(total_mb);
    let available = available_mb.min(total_mb);
    if available < free_floor || requested_mb > available - free_floor {
        return Some(format!("Available memory is too low to load this model safely: it needs about {} free and {} is available. Finish other work or choose a smaller model.", gb(requested_mb + free_floor), gb(available)));
    }
    None
}

/// The first model of `ladder` (best first, `(id, requested_mb)`) that loads now; when none does, the smallest that the machine could ever run, which loads once memory frees.
pub(crate) fn recommend<'a>(ladder: &[(&'a str, u64)], total_mb: u64, available_mb: u64) -> Option<&'a str> {
    ladder
        .iter()
        .find(|(_, requested)| fits_now(total_mb, available_mb, *requested))
        .or_else(|| ladder.iter().filter(|(_, requested)| fits_budget(total_mb, *requested)).min_by_key(|(_, requested)| *requested))
        .map(|(id, _)| *id)
}

// Granite Vision's high-resolution tiling consumed 11,215 prompt tokens for
// one benchmark image. Its GGUF declares a 131,072-token context. Bound this
// to 16K and reserve another GiB for the larger KV cache (40 layers, 8 KV heads).
const GRANITE_VISION: &str = "granite_vision_3_3_2b_gguf_q4_k_m";

fn catalog_kind(path: &Path) -> Option<&str> {
    path.parent()?.file_name()?.to_str()?.strip_prefix("catalog-")
}

pub(crate) fn context_tokens(path: &Path) -> u32 {
    if catalog_kind(path) == Some(GRANITE_VISION) { 16384 } else { 4096 }
}

pub(crate) fn extra_context_mb(kind: &str) -> u64 {
    if kind == GRANITE_VISION { 1024 } else { 0 }
}

pub(crate) async fn require_model_headroom(gguf: &Path, projection: &Path) -> Result<u64> {
    let weights = fileid_rt::fs::metadata(gguf).await?;
    let vision = fileid_rt::fs::metadata(projection).await?;
    if !weights.is_file() || !vision.is_file() || weights.len() == 0 || vision.len() == 0 { bail!("Model weights must be nonempty regular files") }
    let shards = split_shard_paths(gguf).ok_or_else(|| format_err!("Model shard name is invalid"))?;
    let mut weight_bytes = 0_u64;
    for shard in shards {
        let metadata = fileid_rt::fs::metadata(&shard).await?;
        if !metadata.is_file() || metadata.len() == 0 { bail!("Model shard must be a nonempty regular file"); }
        weight_bytes = weight_bytes.checked_add(metadata.len()).ok_or_else(|| format_err!("Model size is too large"))?;
    }
    admit(catalog_kind(gguf).unwrap_or_default(), weight_bytes, vision.len(), (crate::platform::physical_memory_gb() * 1024.0) as u64, crate::platform::available_memory_mb())
}

fn split_shard_paths(first: &Path) -> Option<Vec<PathBuf>> {
    let name = first.file_name()?.to_str()?;
    let stem = name.strip_suffix(".gguf")?;
    let Some((prefix_index, total_text)) = stem.rsplit_once("-of-") else {
        return Some(vec![first.to_path_buf()]);
    };
    let (prefix, index_text) = prefix_index.rsplit_once('-')?;
    if prefix.is_empty() || index_text.len() != 5 || total_text.len() != 5
        || !index_text.bytes().all(|byte| byte.is_ascii_digit()) || !total_text.bytes().all(|byte| byte.is_ascii_digit())
        || index_text != "00001" { return None; }
    let total: u32 = total_text.parse().ok()?;
    if total < 2 { return None; }
    let parent = first.parent()?;
    Some((1..=total).map(|index| parent.join(format!("{prefix}-{index:05}-of-{total:05}.gguf"))).collect())
}

fn admit(kind: &str, weights: u64, projection: u64, total_mb: u64, available_mb: u64) -> Result<u64> {
    let requested = estimate_mb(weights, projection)?.saturating_add(extra_context_mb(kind));
    match rejection(total_mb, available_mb, requested) {
        Some(reason) => Err(MemoryShortfall(reason).into()),
        None => Ok(requested),
    }
}

fn estimate_mb(weights: u64, projection: u64) -> Result<u64> {
    let bytes = weights.checked_add(projection).ok_or_else(||format_err!("Model size is too large"))?;
    let mb = bytes.div_ceil(1_048_576);
    mb.checked_add(mb.div_ceil(4)).and_then(|size|size.checked_add(1024)).ok_or_else(||format_err!("Model memory estimate is too large"))
}

/// A GGUF model's admission estimate from its download size (weights plus projector).
pub fn estimate_download_mb(download_bytes: u64) -> u64 {
    estimate_mb(download_bytes, 0).unwrap_or(u64::MAX)
}

/// Free bytes needed on the models disk to download, stage and assemble an artifact of `download_bytes`.
pub fn required_install_free_bytes(download_bytes: u64) -> u64 {
    const STAGING_HEADROOM: u64 = 512 * 1024 * 1024;
    download_bytes
        .saturating_mul(2)
        .saturating_add(STAGING_HEADROOM)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_granite_vision_expands_context_and_reserves_the_extra_cache() {
        let path = PathBuf::from(format!("catalog-{GRANITE_VISION}/model.gguf"));
        assert_eq!(context_tokens(&path), 16384);
        assert_eq!(context_tokens(Path::new("catalog-granite_other/model.gguf")), 4096);
        let gib = 1_073_741_824;
        assert!(admit("", gib, 0, 8192, 3200).is_ok());
        assert!(is_memory_shortfall(&admit(GRANITE_VISION, gib, 0, 8192, 3200).unwrap_err()));
    }

    #[test]
    fn shared_memory_admission_reserves_system_headroom() {
        struct Fixture {
            total_mb:u64,
            available_mb:u64,
            requested_mb:u64,
            accepted:bool,
        }
        fileid_json::object!(de Fixture { total_mb: "totalMB", available_mb: "availableMB", requested_mb: "requestedMB", accepted: "accepted" });
        let fixtures: Vec<Fixture> = fileid_json::from_str(include_str!("../../../../../../shared/test-corpus/model-memory-admission.json")).unwrap();
        for fixture in fixtures { assert_eq!(rejection(fixture.total_mb,fixture.available_mb,fixture.requested_mb).is_none(),fixture.accepted); }
        assert_eq!(estimate_mb(4*1_048_576,4*1_048_576).unwrap(),1034);
        assert!(estimate_mb(u64::MAX,1).is_err());
    }

    #[test]
    fn a_load_refused_for_memory_is_a_shortfall_other_models_may_answer() {
        let gib = 1_073_741_824;
        let busy = admit("", 2 * gib, 0, 8192, 3000).unwrap_err();
        assert!(is_memory_shortfall(&busy), "{busy}");
        assert!(admit("", gib, 0, 8192, 3600).is_ok());
        assert!(!is_memory_shortfall(&admit("", u64::MAX, 1, 8192, 3000).unwrap_err()));
    }

    #[test]
    fn static_fit_and_live_fit_share_one_budget() {
        for (total, requested) in [(8192, 5120), (8192, 6145), (16384, 12288), (16384, 12289), (65536, 57344), (0, 1024), (16384, 0)] {
            let reserve = reserve_mb(total);
            assert_eq!(fits_budget(total, requested), requested > 0 && total > reserve && requested <= total - reserve);
            if !fits_budget(total, requested) {
                assert!(!fits_now(total, u64::MAX / 2, requested), "a model over budget never loads, however much is free");
            }
        }
        assert!(fits_now(16384, 16384, 12288 - 2048));
        assert!(rejection(16384, 6144, 8704).unwrap().contains("needs about 9.5 GB free and 6.0 GB is available"));
    }

    #[test]
    fn split_weight_paths_are_exact_and_exclude_unrelated_gguf_files() {
        let first = Path::new("C:/models/model-00001-of-00003.gguf");
        assert_eq!(split_shard_paths(first).unwrap(), [
            PathBuf::from("C:/models/model-00001-of-00003.gguf"),
            PathBuf::from("C:/models/model-00002-of-00003.gguf"),
            PathBuf::from("C:/models/model-00003-of-00003.gguf"),
        ]);
        assert_eq!(split_shard_paths(Path::new("C:/models/model.gguf")).unwrap(), [PathBuf::from("C:/models/model.gguf")]);
        assert!(split_shard_paths(Path::new("C:/models/model-00002-of-00003.gguf")).is_none());
        assert!(split_shard_paths(Path::new("C:/models/model-1-of-3.gguf")).is_none());
    }

    #[test]
    fn recommendation_follows_the_shared_fixture() {
        struct Candidate { id: String, requested_mb: u64 }
        fileid_json::object!(de Candidate { id: "id", requested_mb: "requestedMB" });
        struct Case {
            total_mb: u64,
            available_mb: u64,
            ladder: Vec<Candidate>,
            expected: Option<String>,
        }
        fileid_json::object!(de Case { total_mb: "totalMB", available_mb: "availableMB", ladder: "ladder", expected: "expected" });
        let cases: Vec<Case> = fileid_json::from_str(include_str!("../../../../../../shared/test-corpus/model-recommendation.json")).unwrap();
        for case in cases {
            let ladder: Vec<(&str, u64)> = case.ladder.iter().map(|c| (c.id.as_str(), c.requested_mb)).collect();
            assert_eq!(recommend(&ladder, case.total_mb, case.available_mb), case.expected.as_deref(), "{}MB total, {}MB free", case.total_mb, case.available_mb);
        }
    }
}
