//! `prewarmModel` IPC handler: downloads every file of the requested model bundle, emits progress events, and drops a `.installed` sentinel when all files land (the app's ModelInstallerService polls it to flip the model to `Installed`).
//!
//! In-flight dedupe stops repeated "Install all" clicks racing on the .part file (one call's rename(.part → final) while another still streams into it).

use crate::util::error::format_err;
use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, OnceLock};

use crate::util::sync::Mutex;

use crate::downloader::{
    download_parallel, required_install_free_bytes, DownloadProgress, DownloadRequest,
};
use crate::ipc::{
    sink::Sink, EngineError, EventPayload, IpcEvent, ModelDownloadProgress, Wrap,
};
use crate::models::mlx;
use crate::models::registry::{self, LookupResult, ModelFile};
use crate::platform;
use crate::util;

static IN_FLIGHT: OnceLock<Mutex<HashSet<String>>> = OnceLock::new();

fn in_flight_downloads() -> &'static Mutex<HashSet<String>> {
    IN_FLIGHT.get_or_init(|| Mutex::new(HashSet::new()))
}

pub(crate) fn any_download_in_flight() -> bool {
    !in_flight_downloads().lock().is_empty()
}

struct ReleaseOnDrop {
    kind: String,
    set: &'static Mutex<HashSet<String>>,
}

impl Drop for ReleaseOnDrop {
    fn drop(&mut self) {
        self.set.lock().remove(&self.kind);
    }
}

/// Per-model-kind cancel flags: a prewarm polls its own kind's flag, so cancelling one model doesn't abort other concurrent downloads and a fresh prewarm of one kind can't un-cancel another's pending cancel.
static PREWARM_CANCELS: OnceLock<Mutex<std::collections::HashMap<String, Arc<AtomicBool>>>> =
    OnceLock::new();

/// Get-or-create this kind's cancel flag WITHOUT changing its value, so it can't clobber a cancel that raced in after the handler task was spawned. The fresh-start reset is [`reset_prewarm_cancel`].
fn prewarm_cancel_flag(model_kind: &str) -> Arc<AtomicBool> {
    let map = PREWARM_CANCELS.get_or_init(|| Mutex::new(std::collections::HashMap::new()));
    map.lock()
        .entry(model_kind.to_string())
        .or_insert_with(|| Arc::new(AtomicBool::new(false)))
        .clone()
}

/// Resets this kind's flag to un-cancelled, creating it if needed. Called from the PrewarmModel dispatch arm BEFORE the handler task is spawned, so the flag exists before any later CancelPrewarm is processed by the serial stdio loop; otherwise a cancel landing in the spawn→register window was dropped. Other kinds are untouched.
pub fn reset_prewarm_cancel(model_kind: &str) {
    let map = PREWARM_CANCELS.get_or_init(|| Mutex::new(std::collections::HashMap::new()));
    let mut guard = map.lock();
    prune_idle(&mut guard);
    guard
        .entry(model_kind.to_string())
        .or_insert_with(|| Arc::new(AtomicBool::new(false)))
        .store(false, Ordering::Relaxed);
}

/// Each distinct modelKind leaves an entry; once there are many, drop the ones
/// no download holds so a stream of unknown kinds can't grow the map forever.
fn prune_idle(map: &mut std::collections::HashMap<String, Arc<AtomicBool>>) {
    if map.len() >= 256 {
        map.retain(|_, flag| Arc::strong_count(flag) > 1);
    }
}

/// Signals cancellation for one model kind (create-or-set, so a cancel processed before the handler first reads the flag isn't lost), or every known flag when `model_kind` is None. In-flight `download_parallel` calls poll after every chunk and bail.
pub fn cancel_prewarm(model_kind: Option<&str>) {
    let map = PREWARM_CANCELS.get_or_init(|| Mutex::new(std::collections::HashMap::new()));
    let mut guard = map.lock();
    match model_kind {
        Some(kind) => {
            prune_idle(&mut guard);
            guard
                .entry(kind.to_string())
                .or_insert_with(|| Arc::new(AtomicBool::new(false)))
                .store(true, Ordering::Relaxed);
            fileid_log::info!(model_kind = kind, "CancelPrewarm received (per-model)");
        }
        None => {
            for flag in guard.values() {
                flag.store(true, Ordering::Relaxed);
            }
            fileid_log::info!("CancelPrewarm received (all in-flight)");
        }
    }
}

/// A TLS pin failure is an interception signal and a full disk is a storage
/// problem — neither is a flaky connection, and "check your connection and
/// Retry" copy would send the user in circles, so each gets its own kind +
/// copy that says what's actually happening.
fn download_failure_kind_and_hint(pin_failure: bool, disk_full: bool) -> (&'static str, &'static str) {
    if pin_failure {
        (
            "download_tls_pin_failed",
            "Something on this network, such as a company proxy, antivirus or a \
             sign-in page, is getting in the way of the secure download. \
             Trying again on the same network won't help. Use a different network.",
        )
    } else if disk_full {
        (
            "model_download_disk_full",
            "The disk is full. Installing an AI model needs about twice its \
             download size in free space. Free up space, then try again. \
             What has already downloaded is kept.",
        )
    } else {
        (
            "model_download_failed",
            "Large model downloads can take several minutes — \
             check your connection and click Retry. Downloads \
             resume from where they stopped, so no progress is lost.",
        )
    }
}

/// The Mac app's MLX models (app-hosted engine only), as `VLMDownloader` fetches them: a verified install needs no network, otherwise the pinned revision's file listing becomes the download plan. `None` once the prewarm has reported its outcome.
async fn prepare_repo_install(
    sink: &Sink,
    model_kind: &str,
    repo: &'static mlx::Repo,
    http_client: &fileid_http::Client,
    cancel: &Arc<AtomicBool>,
) -> Option<mlx::Plan> {
    if !mlx::terms_accepted(repo) {
        let message = format!("Open FileID and accept the {} before downloading or using {}.", mlx::license_name(repo), repo.display_name);
        sink.send(EngineError::new("model_license_not_accepted", message).with_model(model_kind.to_string()).into_event()).await;
        return None;
    }
    let verified = fileid_rt::task::spawn_blocking(move || mlx::installed(repo) && mlx::mark_installed(repo).is_ok()).await.unwrap_or(false);
    if verified {
        sink.send(IpcEvent::now(EventPayload::ModelDownloadProgress(Wrap::new(ModelDownloadProgress {
            model_kind: model_kind.to_string(),
            fraction: 1.0,
            message: format!("{} already installed", repo.display_name),
            bytes_done: None,
            total_bytes: None,
        }))))
        .await;
        fileid_log::info!(model_kind, outcome = "already_installed", "[PREWARM] exiting");
        return None;
    }
    let failed = |message: String| EngineError::new("prewarm_failed", format!("Prewarm {} failed: {message}", repo.display_name)).with_model(model_kind.to_string()).into_event();
    let Some(dir) = mlx::model_dir(repo) else {
        sink.send(failed("FileID couldn't resolve its Hugging Face model folder.".into())).await;
        return None;
    };
    if crate::util::read_only::require_writable(&dir).and_then(|()| std::fs::create_dir_all(&dir)).is_err() {
        sink.send(failed("The model folder isn't writable.".into())).await;
        return None;
    }
    let scratch = dir.join(format!(".fileid-listing-{}.json", std::process::id()));
    let listing = match crate::downloader::fetch_repo_listing(http_client.clone(), repo.repo, repo.revision, &scratch, cancel.clone()).await {
        Ok(listing) => listing,
        Err(err) => {
            if cancel.load(Ordering::Relaxed) {
                sink.send(EngineError::new("prewarm_cancelled", format!("Download of {model_kind} cancelled.")).with_model(model_kind.to_string()).into_event()).await;
                return None;
            }
            fileid_log::warn!(model_kind, "model file listing failed; details suppressed");
            let (kind, hint) = download_failure_kind_and_hint(crate::downloader::chain_has_pin_failure(&err), crate::downloader::chain_has_disk_full(&err));
            sink.send(EngineError::new(kind, format!("Couldn't list the files of {}.\n\n{hint}", repo.display_name)).with_model(model_kind.to_string()).into_event()).await;
            return None;
        }
    };
    match fileid_rt::task::spawn_blocking(move || mlx::parse_listing(&listing).and_then(|files| mlx::plan(repo, files))).await {
        Ok(Ok(plan)) => Some(plan),
        Ok(Err(err)) => {
            sink.send(failed(err.to_string())).await;
            None
        }
        Err(_) => {
            sink.send(failed("The download plan could not be made.".into())).await;
            None
        }
    }
}

/// Attest every file of an MLX install in the Swift engine's record format
/// (`.fileid-verified-<revision>` + `-v2`) and drop `.fileid-installed`.
async fn finish_repo_install(sink: &Sink, model_kind: &str, plan: mlx::Plan, total_bytes: u64) {
    let display_name = plan.repo.display_name;
    match fileid_rt::task::spawn_blocking(move || mlx::finish(&plan)).await {
        Ok(Ok(())) => {
            sink.send(IpcEvent::now(EventPayload::ModelDownloadProgress(Wrap::new(ModelDownloadProgress {
                model_kind: model_kind.to_string(),
                fraction: 1.0,
                message: format!("{display_name} installed"),
                bytes_done: Some(total_bytes),
                total_bytes: Some(total_bytes),
            }))))
            .await;
            fileid_log::info!(model_kind, outcome = "installed", "[PREWARM] exiting");
        }
        outcome => {
            let reason = match outcome {
                Ok(Err(err)) => err.to_string(),
                _ => "verification stopped unexpectedly".into(),
            };
            let message = format!("Couldn't verify {display_name}: {reason}. The model was not marked installed; try again.");
            sink.send(EngineError::new("model_integrity_failed", message).with_model(model_kind.to_string()).into_event()).await;
            fileid_log::warn!(model_kind, outcome = "verification_failed", "[PREWARM] exiting");
        }
    }
}

#[cfg(test)]
async fn write_install_sentinel(model: &registry::Model, tmp: &std::path::Path) -> std::io::Result<()> {
    let body = registry::installation_attestation(model)
        .ok_or_else(|| std::io::Error::other("installed model files are missing or unreadable"))?;
    fileid_rt::fs::write(tmp, body).await
}

pub(crate) async fn handle_prewarm_model(
    sink: Sink,
    model_kind: String,
    http_client: fileid_http::Client,
) {
    crate::pipeline::catch_up::forget_careful_reader_failures();
    if face_grouping_refused(&model_kind) {
        let message = "Read and accept the face grouping note in FileID before downloading the face models.";
        sink.send(EngineError::new("model_license_not_accepted", message).with_model(model_kind.clone()).into_event()).await;
        return;
    }
    // The Mac app's engine prewarms an MLX model by verifying or downloading the repo, writing its install records, then loading it through FileIDAppleKit.
    #[cfg(all(target_os = "macos", feature = "apple-adapters"))]
    if crate::apple::vlm::model_spec(&model_kind).is_ok() {
        let cancel = prewarm_cancel_flag(&model_kind);
        if let Some(repo) = mlx::repo(&model_kind) {
            install_model(sink.clone(), model_kind.clone(), http_client).await;
            let installed = fileid_rt::task::spawn_blocking(move || mlx::installed(repo)).await.unwrap_or(false);
            if !installed || cancel.load(Ordering::Relaxed) {
                return;
            }
        }
        return super::mlx_models::prewarm(sink, model_kind, cancel).await;
    }
    install_model(sink, model_kind, http_client).await;
}

/// A face model downloads only after the face grouping note was accepted on this device.
pub(crate) fn face_grouping_refused(model_kind: &str) -> bool {
    crate::models::face_grouping::is_face_kind(model_kind)
        && !crate::paths::root().is_ok_and(|root| crate::models::face_grouping::accepted(&root))
}

async fn install_model(sink: Sink, model_kind: String, http_client: fileid_http::Client) {
    // Immediate "Queued" event so the welcome sheet row leaves its captionless spinner as soon as the engine sees the command.
    sink.send(IpcEvent::now(EventPayload::ModelDownloadProgress(Wrap::new(
        ModelDownloadProgress {
            model_kind: model_kind.clone(),
            fraction: 0.0,
            message: "Queued — starting download…".to_string(),
            bytes_done: None,
            total_bytes: None,
        },
    ))))
    .await;

    fileid_log::info!(model_kind = %model_kind, "[PREWARM] entered handler");

    let in_flight = in_flight_downloads();
    // Check + insert under a short-lived guard. The MutexGuard is
    // !Send, so we MUST drop it before the first .await below.
    let already_in_flight = {
        let mut guard = in_flight.lock();
        if guard.contains(&model_kind) {
            true
        } else {
            guard.insert(model_kind.clone());
            false
        }
    };
    if already_in_flight {
        fileid_log::info!(model = %model_kind, "prewarm already in flight; ignoring duplicate request");
        sink.send(IpcEvent::now(EventPayload::ModelDownloadProgress(Wrap::new(
            ModelDownloadProgress {
                model_kind: model_kind.clone(),
                fraction: 0.0,
                message: "Already downloading…".to_string(),
                bytes_done: None,
                total_bytes: None,
            },
        ))))
        .await;
        fileid_log::info!(model_kind = %model_kind, outcome = "duplicate_in_flight", "[PREWARM] exiting");
        return;
    }
    let _release = ReleaseOnDrop {
        kind: model_kind.clone(),
        set: in_flight,
    };
    // Model downloads and warm-up can outlive the user's active session: keep the machine awake but let the display dim.
    let _sleep = platform::SleepGuard::acquire();

    let cancel = prewarm_cancel_flag(&model_kind);

    // Distinguish "the engine can't resolve its models dir" (a storage/env
    // misconfig that makes `lookup_full` return Unknown for EVERY kind) from a
    // genuinely unregistered kind — otherwise the unknown-kind message below
    // would mislead the user into thinking the model itself is the problem.
    if let Err(err) = crate::paths::models_dir() {
        sink.send(EngineError::new(
            "models_dir_unavailable",
            "FileID couldn't find where it keeps AI models, so this model can't be downloaded. Quit and reopen FileID; if it keeps happening, reinstall FileID.",
        )
        .with_model(model_kind.clone())
        .into_event())
        .await;
        fileid_log::warn!(model_kind = %model_kind, error = %err, outcome = "models_dir_unavailable", "[PREWARM] exiting");
        return;
    }

    let repo_plan = match mlx::repo(&model_kind) {
        Some(repo) => match prepare_repo_install(&sink, &model_kind, repo, &http_client, &cancel).await {
            Some(plan) => Some(plan),
            None => return,
        },
        None => None,
    };

    let found = repo_plan.as_ref().map(|plan| LookupResult::Found(plan.fetch.clone()));
    let model = match found.unwrap_or_else(|| registry::lookup_full(&model_kind)) {
        LookupResult::Found(m) => m,
        LookupResult::Unknown => {
            sink.send(EngineError::new(
                "unknown_model",
                "This copy of FileID doesn't have that AI model. Reinstall FileID, then try again.",
            )
            .with_model(model_kind.clone())
            .into_event())
            .await;
            fileid_log::warn!(model_kind = %model_kind, outcome = "unknown_model", "[PREWARM] exiting");
            return;
        }
    };

    fileid_log::info!(model = %model.id, files = model.files.len(), "starting prewarm");

    if registry::installation_complete(&model) {
        sink.send(IpcEvent::now(EventPayload::ModelDownloadProgress(Wrap::new(
            ModelDownloadProgress {
                model_kind: model_kind.clone(),
                fraction: 1.0,
                message: format!("{} already installed", model.display_name),
                bytes_done: None,
                total_bytes: None,
            },
        ))))
        .await;
        fileid_log::info!(model_kind = %model_kind, outcome = "already_installed", "[PREWARM] exiting");
        return;
    }

    // A bundle is read-only. If it changed after registry resolution, retries and replacement installs still land in the user store.
    let model = registry::download_destinations(&model);

    let total_bytes_estimate: u64 = model.files.iter().map(|f| f.approx_bytes).sum();
    let required_free = required_install_free_bytes(total_bytes_estimate);
    if let Ok(models_dir) = crate::paths::models_dir()
        && let Some(available) = platform::available_disk_bytes(&models_dir)
            && available < required_free {
                sink.send(EngineError::new(
                    "model_download_disk_full",
                    format!(
                        "{} needs about {:.1} GB of free space to download, but only {:.1} GB is free. Free up some space and try again. Nothing was downloaded.",
                        model.display_name,
                        required_free as f64 / 1_073_741_824.0,
                        available as f64 / 1_073_741_824.0,
                    ),
                )
                .with_model(model_kind.clone())
                .into_event())
                .await;
                fileid_log::warn!(model_kind = %model_kind, required_free, available, outcome = "insufficient_disk", "[PREWARM] exiting");
                return;
            }
    let total_estimate = total_bytes_estimate.max(1);
    let file_count = model.files.len();

    let per_file_done: Arc<Vec<AtomicU64>> =
        Arc::new((0..file_count).map(|_| AtomicU64::new(0)).collect());

    // Partition into regular vs zip files. Zip files run sequentially
    // because the post-download extract step mutates DLL search paths and
    // is order-sensitive (llama.cpp runtimes).
    let mut regular_indices: Vec<usize> = Vec::with_capacity(file_count);
    let mut zip_indices: Vec<usize> = Vec::with_capacity(file_count);
    for (idx, file) in model.files.iter().enumerate() {
        if file.dest.extension().and_then(|s| s.to_str()) == Some("zip") {
            zip_indices.push(idx);
        } else {
            regular_indices.push(idx);
        }
    }

    let make_progress_cb = |idx: usize, file: &ModelFile, label: String| {
        let model_kind_local = model_kind.clone();
        let display_name = model.display_name.to_string();
        let sink_for_progress = sink.clone();
        let per_file_done = per_file_done.clone();
        let file_bytes_mb = file.approx_bytes / (1024 * 1024);
        let file_label_for_msg = label;
        move |p: DownloadProgress| {
            per_file_done[idx].store(p.bytes_done, Ordering::Relaxed);
            let cur_total: u64 = per_file_done
                .iter()
                .map(|c| c.load(Ordering::Relaxed))
                .sum();
            let fraction = (cur_total as f64) / (total_estimate as f64);
            let msg = if file_count == 1 {
                format!("Downloading {display_name}…")
            } else {
                format!(
                    "Downloading {display_name} — {file_label_for_msg} ({of} of {total}, ~{mb} MB)",
                    of = idx + 1,
                    total = file_count,
                    mb = file_bytes_mb,
                )
            };
            let event = IpcEvent::now(EventPayload::ModelDownloadProgress(Wrap::new(
                ModelDownloadProgress {
                    model_kind: model_kind_local.clone(),
                    fraction: fraction.min(0.999),
                    message: msg,
                    bytes_done: Some(cur_total),
                    total_bytes: Some(total_estimate),
                },
            )));
            // Send inline (drop-on-full) rather than via a spawned task. Spawning
            // a task per callback gave no ordering guarantee, so a later,
            // higher-fraction event could reach the channel before an earlier,
            // lower one and bounce the progress bar backward. try_send preserves
            // emission order; progress is throttled upstream so drops are benign.
            let _ = sink_for_progress.try_send(event);
        }
    };

    // Run regular (non-zip) files in parallel. The downloader's global HTTP
    // semaphore caps total concurrent requests so this doesn't worsen
    // cross-model rate-limit pressure.
    let mut regular_handles: Vec<
        fileid_rt::task::JoinHandle<Result<(), (String, PathBuf, crate::util::error::Error)>>,
    > = Vec::with_capacity(regular_indices.len());
    for idx in regular_indices.iter().copied() {
        let file = model.files[idx].clone();
        let label = file
            .dest
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("file")
            .to_string();
        let file_bytes_mb = file.approx_bytes / (1024 * 1024);
        fileid_log::info!(
            model_kind = %model_kind,
            file_idx = idx,
            file_total = file_count,
            file = %label,
            file_mb = file_bytes_mb,
            "[PREWARM] starting file (parallel)"
        );
        let http_client = http_client.clone();
        let cancel = cancel.clone();
        let progress_cb = make_progress_cb(idx, &file, label.clone());
        let req = DownloadRequest {
            url: file.url.clone(),
            destination: file.dest.clone(),
            expected_sha256: file.sha256.clone(),
            expected_bytes: Some(file.approx_bytes),
        };
        let label_for_err = label.clone();
        let dest_for_err = file.dest.clone();
        regular_handles.push(fileid_rt::spawn(async move {
            download_parallel(http_client, req, cancel, progress_cb)
                .await
                .map_err(|e| (label_for_err, dest_for_err, e))
        }));
    }

    // Collect EVERY failed file, not just the first — a multi-file or
    // multi-pack failure must not be masked by reporting only one. Each is
    // logged on its own, then surfaced as a single combined error.
    let mut errs: Vec<(String, PathBuf, crate::util::error::Error)> = Vec::new();
    for h in regular_handles {
        match h.await {
            Ok(Ok(())) => {}
            Ok(Err(triple)) => errs.push(triple),
            Err(join_err) => {
                errs.push(("(task)".into(), PathBuf::new(), format_err!(join_err)));
            }
        }
    }
    if !cancel.load(Ordering::Relaxed) {
        errs.retain(|(label, dest, _)| {
            let keep = !crate::models::registry::is_optional_artifact(dest);
            if !keep {
                fileid_log::warn!(file = %label, "optional model file could not be downloaded; the model works without it");
            }
            keep
        });
    }
    if !errs.is_empty() {
        // A user-initiated cancel is not a network failure: surface a benign
        // event the app suppresses (ModelInstallerService treats
        // "prewarm_cancelled" as a no-op) instead of a red "download failed —
        // check your connection / Retry" pill.
        if cancel.load(Ordering::Relaxed) {
            sink.send(EngineError::new(
                "prewarm_cancelled",
                "The AI model download was stopped.",
            )
            .with_model(model_kind.clone())
            .into_event())
            .await;
            fileid_log::info!(model_kind = %model_kind, outcome = "cancelled", "[PREWARM] exiting");
            return;
        }
        for (label, _, _) in &errs {
            fileid_log::warn!(file = %label, "model download failed; path-bearing details suppressed");
        }
        let (first_label, first_dest, _) = &errs[0];
        let summary = if errs.len() == 1 {
            format!("Couldn't download {first_label}")
        } else {
            format!("Couldn't download {} files", errs.len())
        };
        let pin_failure = errs
            .iter()
            .any(|(_, _, err)| crate::downloader::chain_has_pin_failure(err));
        let disk_full = errs
            .iter()
            .any(|(_, _, err)| crate::downloader::chain_has_disk_full(err));
        let (kind, hint) = download_failure_kind_and_hint(pin_failure, disk_full);
        sink.send(EngineError::new(
            kind,
            format!("{summary}.\n\n{hint}"),
        )
        .with_path(first_dest.display().to_string())
        .with_model(model_kind.clone())
        .into_event())
        .await;
        fileid_log::warn!(model_kind = %model_kind, outcome = "download_failed", error_kind = kind, failed = errs.len(), "[PREWARM] exiting");
        return;
    }
    for idx in regular_indices.iter().copied() {
        per_file_done[idx].store(model.files[idx].approx_bytes, Ordering::Relaxed);
    }

    for idx in zip_indices.iter().copied() {
        let file = &model.files[idx];
        let label = file
            .dest
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("file")
            .to_string();
        let file_bytes_mb = file.approx_bytes / (1024 * 1024);
        fileid_log::info!(
            model_kind = %model_kind,
            file_idx = idx,
            file_total = file_count,
            file = %label,
            file_mb = file_bytes_mb,
            "[PREWARM] starting file (zip, sequential)"
        );
        let progress_cb = make_progress_cb(idx, file, label.clone());
        let req = DownloadRequest {
            url: file.url.clone(),
            destination: file.dest.clone(),
            expected_sha256: file.sha256.clone(),
            expected_bytes: Some(file.approx_bytes),
        };
        if let Err(err) =
            download_parallel(http_client.clone(), req, cancel.clone(), progress_cb).await
        {
            if cancel.load(Ordering::Relaxed) {
                sink.send(EngineError::new(
                    "prewarm_cancelled",
                    "The AI model download was stopped.",
                )
                .with_model(model_kind.clone())
                .into_event())
                .await;
                fileid_log::info!(model_kind = %model_kind, outcome = "cancelled", "[PREWARM] exiting");
                return;
            }
            fileid_log::warn!(file = %label, "model download failed; path-bearing details suppressed");
            let (kind, hint) = download_failure_kind_and_hint(
                crate::downloader::chain_has_pin_failure(&err),
                crate::downloader::chain_has_disk_full(&err),
            );
            sink.send(EngineError::new(
                kind,
                format!("Couldn't download {label}.\n\n{hint}"),
            )
            .with_path(file.dest.display().to_string())
            .with_model(model_kind.clone())
            .into_event())
            .await;
            fileid_log::warn!(model_kind = %model_kind, outcome = "download_failed", error_kind = kind, file = %label, "[PREWARM] exiting");
            return;
        }
        let dest = file.dest.clone();
        let extract =
            fileid_rt::task::spawn_blocking(move || util::zip::extract_into_parent(&dest)).await;
        if extract.unwrap_or(Err(format_err!("zip extract panicked"))).is_err() {
            fileid_log::warn!(file = %label, "zip extract failed; path-bearing details suppressed");
            sink.send(EngineError::new(
                "zip_extract_failed",
                format!(
                    "FileID couldn't unpack {label}. Download it again."
                ),
            )
            .with_path(file.dest.display().to_string())
            .with_model(model_kind.clone())
            .into_event())
            .await;
            fileid_log::warn!(model_kind = %model_kind, outcome = "zip_extract_failed", file = %label, "[PREWARM] exiting");
            return;
        }
        let _ = std::fs::remove_file(&file.dest);
        if let Some(parent) = file.dest.parent() {
            // Log path-redacted failures so a pack whose GPU DLLs won't be on the search path is diagnosable; an empty Vec is full success.
            let failed = platform::register_dll_dirs_under(parent);
            for dir in &failed {
                fileid_log::warn!(
                    dir = %platform::redact_path_for_log(dir),
                    "[PREWARM] AddDllDirectory failed for pack dir; its DLLs may not load"
                );
            }
        }
        per_file_done[idx].store(file.approx_bytes, Ordering::Relaxed);
    }

    if let Some(plan) = repo_plan {
        finish_repo_install(&sink, &model_kind, plan, total_bytes_estimate).await;
        return;
    }

    // Atomic write so a kill mid-write can never leave a half-written
    // sentinel that subsequent runs treat as "installed."
    if let Some(sentinel) = registry::sentinel_path(&model) {
        if let Some(parent) = sentinel.parent()
            && let Err(err) = fileid_rt::fs::create_dir_all(parent).await {
                fileid_log::error!(?err, dir = %crate::platform::redact_path_for_log(parent), "could not create .sentinels dir");
                sink.send(EngineError::new(
                    "sentinel_dir_create_failed",
                    format!("FileID downloaded {} but couldn't finish installing it. Try again.", model.display_name),
                )
                .with_path(parent.display().to_string())
                .with_model(model_kind.clone())
                .into_event())
                .await;
                return;
            }
        let Some(attestation) = registry::installation_attestation(&model) else {
            fileid_log::error!(model_kind = %model_kind, "installed model files could not be attested");
            sink.send(EngineError::new(
                "sentinel_attestation_failed",
                format!("FileID downloaded {} but couldn't finish installing it. Try again.", model.display_name),
            )
            .with_model(model_kind.clone())
            .into_event())
            .await;
            return;
        };
        let tmp = sentinel.with_extension("installed.tmp");
        if let Err(err) = fileid_rt::fs::write(&tmp, attestation.as_bytes()).await {
            fileid_log::error!(?err, tmp = %crate::platform::redact_path_for_log(&tmp), "sentinel tmp write failed");
            // A failed write can leave a partial .tmp behind; remove it (mirroring
            // the rename path below) so a half-written marker isn't left on disk.
            let _ = fileid_rt::fs::remove_file(&tmp).await;
            sink.send(EngineError::new(
                "sentinel_write_failed",
                format!("FileID downloaded {} but couldn't finish installing it. Try again.", model.display_name),
            )
            .with_path(tmp.display().to_string())
            .with_model(model_kind.clone())
            .into_event())
            .await;
            return;
        }
        if let Err(err) = fileid_rt::fs::rename(&tmp, &sentinel).await {
            fileid_log::error!(
                ?err,
                from = %crate::platform::redact_path_for_log(&tmp),
                to = %crate::platform::redact_path_for_log(&sentinel),
                "sentinel rename failed"
            );
            let _ = fileid_rt::fs::remove_file(&tmp).await;
            sink.send(EngineError::new(
                "sentinel_rename_failed",
                format!("FileID downloaded {} but couldn't finish installing it. Try again.", model.display_name),
            )
            .with_path(sentinel.display().to_string())
            .with_model(model_kind.clone())
            .into_event())
            .await;
            return;
        }
    }

    sink.send(IpcEvent::now(EventPayload::ModelDownloadProgress(Wrap::new(
        ModelDownloadProgress {
            model_kind: model_kind.clone(),
            fraction: 1.0,
            message: format!("{} installed", model.display_name),
            bytes_done: Some(total_bytes_estimate),
            total_bytes: Some(total_bytes_estimate),
        },
    ))))
    .await;
    fileid_log::info!(model_kind = %model_kind, outcome = "installed", "[PREWARM] exiting");
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::util::hex;

    #[test]
    fn disk_preflight_reserves_parts_final_file_and_staging_headroom() {
        let gib = 1024_u64 * 1024 * 1024;
        assert_eq!(required_install_free_bytes(3 * gib), 6 * gib + 512 * 1024 * 1024);
        assert_eq!(required_install_free_bytes(u64::MAX), u64::MAX);
    }

    // Per-model cancel registry: cancelling one kind must not touch another. Unique kind names keep the process-global static from cross-contaminating parallel tests.
    #[test]
    fn per_model_cancel_is_isolated() {
        let a = prewarm_cancel_flag("test_kind_alpha");
        let b = prewarm_cancel_flag("test_kind_beta");
        cancel_prewarm(Some("test_kind_alpha"));
        assert!(a.load(Ordering::Relaxed), "the cancelled kind's flag must be set");
        assert!(!b.load(Ordering::Relaxed), "a different kind's flag must NOT be set");
        reset_prewarm_cancel("test_kind_alpha");
        assert!(!a.load(Ordering::Relaxed), "reset clears its own kind's flag");
        assert!(!b.load(Ordering::Relaxed), "and still leaves the other kind untouched");
        // A cancel arriving BEFORE the flag was ever fetched must still record (create-or-set).
        cancel_prewarm(Some("test_kind_gamma"));
        assert!(
            prewarm_cancel_flag("test_kind_gamma").load(Ordering::Relaxed),
            "a cancel before first fetch must still be recorded"
        );
    }
    #[fileid_rt::test]
    async fn prewarm_sentinel_accepts_extracted_runtime_and_pinned_weight() {

        let root = std::env::temp_dir().join(format!(
            "fileid-prewarm-sentinel-{}-{}",
            std::process::id(),
            crate::util::uuid::Uuid::new_v4()
        ));
        let runtime = root.join("runtime");
        let weights = root.join("weights");
        std::fs::create_dir_all(&runtime).unwrap();
        std::fs::create_dir_all(&weights).unwrap();
        let server = runtime.join("llama-server");
        let cli = runtime.join("llama-mtmd-cli");
        let mtmd = runtime.join("libmtmd.so");
        std::fs::write(&server, b"server-a").unwrap();
        std::fs::write(&cli, b"cli").unwrap();
        std::fs::write(&mtmd, b"library").unwrap();
        let runtime_model = registry::Model {
            id: "test_runtime",
            display_name: "Test runtime",
            files: vec![ModelFile {
                url: "https://huggingface.co/test/llama-runtime.zip".into(),
                dest: runtime.join("llama-runtime.zip"),
                sha256: Some("00".repeat(32)),
                approx_bytes: 1,
            }],
        };
        let sentinel = root.join("runtime.installed");
        std::fs::write(&sentinel, runtime_model.id).unwrap();
        assert!(!registry::installation_complete_with_sentinel(&runtime_model, &sentinel));
        let tmp = root.join("runtime.installed.tmp");
        write_install_sentinel(&runtime_model, &tmp).await.unwrap();
        std::fs::rename(&tmp, &sentinel).unwrap();
        assert!(registry::installation_complete_with_sentinel(&runtime_model, &sentinel));
        std::fs::write(&server, b"server-b").unwrap();
        assert!(!registry::installation_complete_with_sentinel(&runtime_model, &sentinel));
        std::fs::write(&server, b"server-a").unwrap();
        std::fs::remove_file(&cli).unwrap();
        assert!(!registry::installation_complete_with_sentinel(&runtime_model, &sentinel));

        let weight = weights.join("model.onnx");
        std::fs::write(&weight, b"weight-a").unwrap();
        let weight_model = registry::Model {
            id: "test_weights",
            display_name: "Test weights",
            files: vec![ModelFile {
                url: "https://huggingface.co/test/model.onnx".into(),
                dest: weight.clone(),
                sha256: Some(hex::encode(crate::util::sha256::Sha256::digest(b"weight-a"))),
                approx_bytes: 8,
            }],
        };
        let weight_sentinel = root.join("weights.installed");
        write_install_sentinel(&weight_model, &weight_sentinel).await.unwrap();
        assert!(registry::installation_complete_with_sentinel(
            &weight_model,
            &weight_sentinel
        ));
        std::fs::write(weight, b"weight-b").unwrap();
        assert!(!registry::installation_complete_with_sentinel(
            &weight_model,
            &weight_sentinel
        ));
        std::fs::remove_dir_all(root).unwrap();
    }
}
