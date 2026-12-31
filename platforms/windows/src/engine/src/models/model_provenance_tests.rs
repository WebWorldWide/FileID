use crate::util::hex;
use super::*;
use crate::models::test_support::receipt;
use std::sync::{atomic::AtomicU64, Barrier};
use std::time::Duration;

fn root() -> PathBuf {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let path = std::env::temp_dir().join(format!(
        "fileid-model-provenance-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    let _ = std::fs::remove_dir_all(&path);
    std::fs::create_dir(&path).unwrap();
    println!("Generated model provenance state retained: {}", path.display());
    path
}
fn files(root: &Path) -> Vec<registry::FileEntry> {
    ["model.generated", "projector.generated"]
        .iter()
        .map(|name| {
            let data = format!("generated model bytes for {name}; not usable weights").into_bytes();
            let dest = root.join(name);
            std::fs::write(&dest, &data).unwrap();
            registry::FileEntry {
                url: "fixture://generated-not-downloaded".into(),
                dest,
                sha256: Some(hex::encode(Sha256::digest(&data))),
                approx_bytes: data.len() as u64,
            }
        })
        .collect()
}
fn scheduler() -> Arc<ResourceScheduler> {
    ResourceScheduler::new(|| (16384, 12000), 1, 1)
}
async fn verify(files: Vec<registry::FileEntry>, s: Arc<ResourceScheduler>) -> Result<VerifiedModel> {
    run_verification(s, Arc::new(AtomicBool::new(false)), move |cancelled| {
        verify_files("generated-model", "generated-registry", files, cancelled)
    })
    .await
}
#[fileid_rt::test]
async fn model_provenance_matching_pinned_pair_returns_canonical_paths_without_loading() {
    let root = root();
    let entries = files(&root);
    let paths = entries
        .iter()
        .map(|f| std::fs::canonicalize(&f.dest).unwrap())
        .collect::<Vec<_>>();
    let s = scheduler();
    let model = verify(entries, s.clone()).await.unwrap();
    let (a, b) = model.paths();
    assert_eq!(a, paths[0]);
    assert_eq!(b, paths[1]);
    assert_eq!(model.registry_id, "generated-registry");
    model.trace_verified_bytes();
    assert_eq!((s.snapshot().memory_mb, s.snapshot().cpu, s.snapshot().io), (0, 0, 0));
    receipt(
        &root,
        fileid_json::json!({"pinnedPairMatched":true,"nativeLoaded":false,"activeModel":false,"resourcesBeforeModelAdmission":0}),
    );
}

#[fileid_rt::test]
async fn model_provenance_verifies_every_split_shard_and_returns_first_shard_and_projector() {
    let root = root();
    let mut entries = files(&root);
    let data = b"generated second shard";
    let second = root.join("model-00002-of-00002.gguf");
    std::fs::write(&second, data).unwrap();
    entries[0].dest = root.join("model-00001-of-00002.gguf");
    std::fs::rename(root.join("model.generated"), &entries[0].dest).unwrap();
    entries[1].dest = root.join("mmproj.gguf");
    std::fs::rename(root.join("projector.generated"), &entries[1].dest).unwrap();
    entries[0].url = "fixture://first-shard".into();
    entries[1].url = "fixture://projector".into();
    let first_data = std::fs::read(&entries[0].dest).unwrap();
    entries[0].sha256 = Some(hex::encode(Sha256::digest(&first_data)));
    entries[1].sha256 = Some(hex::encode(Sha256::digest(std::fs::read(&entries[1].dest).unwrap())));
    entries[0].approx_bytes = first_data.len() as u64;
    entries[1].approx_bytes = std::fs::metadata(&entries[1].dest).unwrap().len();
    entries.insert(1, registry::FileEntry {
        url: "fixture://second-shard".into(), dest: second.clone(),
        sha256: Some(hex::encode(Sha256::digest(data))), approx_bytes: data.len() as u64,
    });
    let mut corrupt_shard = entries.clone();
    corrupt_shard[1].sha256 = Some("0".repeat(64));
    assert!(verify_files("fixture", "fixture", corrupt_shard, &|| false).is_err());
    let model = verify(entries, scheduler()).await.unwrap();
    let (first, projector) = model.paths();
    assert_eq!(first, &std::fs::canonicalize(root.join("model-00001-of-00002.gguf")).unwrap());
    assert_eq!(projector, &std::fs::canonicalize(root.join("mmproj.gguf")).unwrap());

    let mut incomplete = files(&root);
    incomplete[0].dest = root.join("missing-shard.gguf");
    incomplete[0].sha256 = Some(hex::encode(Sha256::digest(b"missing")));
    assert!(verify_files("fixture", "fixture", incomplete, &|| false).is_err());
}
#[fileid_rt::test]
async fn model_provenance_pin_mismatch_is_typed_and_never_fallback_permission() {
    let root = root();
    let mut entries = files(&root);
    entries[0].sha256 = Some("0".repeat(64));
    let s = scheduler();
    let error = verify(entries, s.clone()).await.unwrap_err();
    assert!(error.downcast_ref::<HostAdmissionError>().is_some());
    assert!(format!("{error:#}").contains("pinned SHA256"));
    assert!(!super::super::native_admission::startup_allows_cli_fallback(
        &error,
        &super::super::native_process::ProcessTracker::default()
    ));
    assert_eq!(s.snapshot().memory_mb, 0);
    receipt(
        &root,
        fileid_json::json!({"badPinTyped":true,"fallbackFromRefusal":false,"nativeLoaded":false}),
    );
}
#[test]
fn model_provenance_missing_malformed_pins_wrong_arity_and_duplicate_files_refuse() {
    let root = root();
    let mut entries = files(&root);
    entries[0].sha256 = None;
    assert!(verify_files("fixture", "fixture", entries, &|| false).is_err());
    let mut entries = files(&root);
    entries[0].sha256 = Some("not-a-pin".into());
    assert!(verify_files("fixture", "fixture", entries, &|| false).is_err());
    let entries = files(&root);
    assert!(verify_files("fixture", "fixture", vec![entries[0].clone()], &|| false).is_err());
    assert!(verify_files(
        "fixture",
        "fixture",
        vec![entries[0].clone(), entries[0].clone()],
        &|| false
    )
    .is_err());
    receipt(
        &root,
        fileid_json::json!({"unverifiableInputsRefused":true,"nativeLoaded":false}),
    );
}
#[test]
fn model_provenance_missing_empty_directory_and_relative_sources_refuse() {
    let root = root();
    let entries = files(&root);
    let mut missing = entries[0].clone();
    missing.dest = root.join("missing");
    assert!(verify_file(missing, &|| false).is_err());
    let mut empty = entries[0].clone();
    empty.dest = root.join("empty");
    std::fs::write(&empty.dest, []).unwrap();
    assert!(verify_file(empty, &|| false).is_err());
    let mut directory = entries[0].clone();
    directory.dest = root.clone();
    assert!(verify_file(directory, &|| false).is_err());
    let mut relative = entries[0].clone();
    relative.dest = PathBuf::from("relative");
    assert!(verify_file(relative, &|| false).is_err());
    receipt(
        &root,
        fileid_json::json!({"unsafeSourcesRefused":true,"nativeLoaded":false}),
    );
}
#[cfg(unix)]
#[test]
fn model_provenance_symlinked_model_is_not_a_regular_pinned_artifact() {
    let root = root();
    let mut entry = files(&root).remove(0);
    let link = root.join("alias");
    std::os::unix::fs::symlink(&entry.dest, &link).unwrap();
    entry.dest = link;
    assert!(format!("{:#}", verify_file(entry, &|| false).unwrap_err()).contains("regular files"));
    std::fs::write(
        root.join("symlink-metadata.json"),
        b"{\"generatedSymlink\":true,\"accepted\":false}",
    )
    .unwrap();
    receipt(&root, fileid_json::json!({"symlinkRefused":true,"nativeLoaded":false}));
}
#[cfg(unix)]
#[test]
fn model_provenance_path_replacement_with_same_bytes_is_detected_during_hash() {
    let root = root();
    let entry = files(&root).remove(0);
    let path = entry.dest.clone();
    let moved = root.join("opened-original");
    let content = std::fs::read(&path).unwrap();
    let calls = std::sync::atomic::AtomicUsize::new(0);
    let cancelled = || {
        if calls.fetch_add(1, Ordering::Relaxed) == 1 {
            std::fs::rename(&path, &moved).unwrap();
            std::fs::write(&path, &content).unwrap();
        }
        false
    };
    let error = verify_file(entry, &cancelled).unwrap_err();
    assert!(format!("{error:#}").contains("changed during verification"));
    receipt(
        &root,
        fileid_json::json!({"sameContentDifferentFileDetected":true,"postVerificationLoaderRaceAccepted":false}),
    );
}
#[fileid_rt::test]
async fn model_provenance_predispatch_cancel_has_no_verification_side_effects() {
    let root = root();
    let s = scheduler();
    let marker = root.join("should-not-run");
    let error = run_verification(s.clone(), Arc::new(AtomicBool::new(true)), move |_| {
        std::fs::write(marker, b"unexpected").unwrap();
        bail!("unexpected verification")
    })
    .await
    .unwrap_err();
    assert!(error.downcast_ref::<HostAdmissionError>().is_some());
    assert!(!root.join("should-not-run").exists());
    assert_eq!(s.snapshot().memory_mb, 0);
    receipt(
        &root,
        fileid_json::json!({"cancelledBeforeWork":true,"nativeLoaded":false}),
    );
}
#[fileid_rt::test]
async fn model_provenance_queued_cancel_releases_waiter_without_hash_or_native_work() {
    let root = root();
    let s = scheduler();
    let blocker = s
        .reserve(
            Demand {
                memory_mb: 8,
                cpu: 1,
                io: 1,
            },
            crate::resource_scheduler::Priority::Interactive,
            || false,
        )
        .unwrap();
    let worker = s.clone();
    let cancel = Arc::new(AtomicBool::new(false));
    let flag = cancel.clone();
    let marker = root.join("should-not-run");
    let task = fileid_rt::spawn(async move {
        run_verification(worker, flag, move |_| {
            std::fs::write(marker, b"unexpected").unwrap();
            bail!("unexpected verification")
        })
        .await
    });
    fileid_rt::time::timeout(Duration::from_secs(5), async {
        while s.snapshot().waiting == 0 {
            fileid_rt::task::yield_now().await;
        }
    })
    .await
    .unwrap();
    cancel.store(true, Ordering::Relaxed);
    let error = task.await.unwrap().unwrap_err();
    assert!(error.downcast_ref::<HostAdmissionError>().is_some());
    assert!(!root.join("should-not-run").exists());
    assert_eq!(s.snapshot().waiting, 0);
    assert_eq!(s.snapshot().memory_mb, 8);
    drop(blocker);
    receipt(
        &root,
        fileid_json::json!({"queuedCancelNoWork":true,"remainingWaiters":0}),
    );
}
#[fileid_rt::test]
async fn model_provenance_abandoned_worker_retains_actual_host_charge_until_end() {
    let root = root();
    let s = scheduler();
    let worker = s.clone();
    let entered = Arc::new(AtomicBool::new(false));
    let started = entered.clone();
    let release = Arc::new(Barrier::new(2));
    let gate = release.clone();
    let abandoned = Arc::new(AtomicBool::new(false));
    let observed = abandoned.clone();
    let task = fileid_rt::spawn(async move {
        run_verification(worker, Arc::new(AtomicBool::new(false)), move |cancelled| {
            started.store(true, Ordering::Relaxed);
            gate.wait();
            observed.store(cancelled(), Ordering::Relaxed);
            bail!("generated verification worker ended")
        })
        .await
    });
    fileid_rt::time::timeout(Duration::from_secs(5), async {
        while !entered.load(Ordering::Relaxed) {
            fileid_rt::task::yield_now().await;
        }
    })
    .await
    .unwrap();
    assert_eq!((s.snapshot().memory_mb, s.snapshot().cpu, s.snapshot().io), (16, 1, 1));
    task.abort();
    assert!(task.await.unwrap_err().is_cancelled());
    assert_eq!(s.snapshot().memory_mb, 16);
    release.wait();
    fileid_rt::time::timeout(Duration::from_secs(5), async {
        while s.snapshot().memory_mb > 0 {
            fileid_rt::task::yield_now().await;
        }
    })
    .await
    .unwrap();
    assert!(abandoned.load(Ordering::Relaxed));
    receipt(
        &root,
        fileid_json::json!({"callerAbandoned":true,"one16MiBChargeHeldThroughActualBlockingWork":true,"workerObservedAbandonment":true,"nativeLoaded":false}),
    );
}
#[fileid_rt::test]
async fn model_provenance_actual_registry_rejects_non_vlm_without_loading_or_download() {
    let error = super::super::vlm_server::VlmServer::start_verified("bge_text", &Arc::new(AtomicBool::new(false)))
        .await
        .err()
        .unwrap();
    assert!(error.downcast_ref::<HostAdmissionError>().is_some());
    assert!(format!("{error:#}").contains("Unknown caption/text"));
}
#[fileid_rt::test]
async fn model_provenance_missing_generated_weights_stops_before_runtime_probe() {
    let root = root();
    let mut entries = files(&root);
    for entry in &mut entries {
        entry.dest = root.join("missing").join(entry.dest.file_name().unwrap());
    }
    let error = verify(entries, scheduler()).await.err().unwrap();
    assert!(error.downcast_ref::<HostAdmissionError>().is_some());
    assert!(format!("{error:#}").contains("Installed model is missing"));
    assert!(!root.join("missing").exists());
    receipt(
        &root,
        fileid_json::json!({"generatedMissingWeightsTyped":true,"runtimeProbeReached":false,"noDownloadOrModelLoad":true}),
    );
}
#[test]
fn model_provenance_actual_persistent_consumer_uses_verified_paths_before_start_admission() {
    let server = include_str!("vlm_server.rs");
    let start = server.find("async fn start_verified(").unwrap();
    let end = server[start..].find("async fn server_binaries").unwrap() + start;
    let function = &server[start..end];
    assert!(function.find("verify_installed(").unwrap() < function.find("Self::start(").unwrap());
    assert!(function.contains("verified.paths()"));
    let handler = include_str!("../commands/deep_analyze.rs");
    assert!(handler.contains("ResidentService::shared().acquire(model_kind, cancel.clone()).await"));
    assert!(!handler.contains("VlmServer::start(&gguf, &mmproj, &cancel).await"));
    let admission = include_str!("native_admission.rs");
    assert!(admission.contains("HostAdmissionError"));
    assert!(admission.contains("tracker.allows_fallback()"));
    let verifier = include_str!("model_provenance.rs");
    assert!(!verifier.contains("reqwest"));
    assert!(!verifier.contains("Demand { memory_mb: 384"));
}
