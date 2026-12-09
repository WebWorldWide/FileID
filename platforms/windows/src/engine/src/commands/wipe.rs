//! `wipeLibrary`: truncates all learned library state on the engine's single writer connection, then clears the
//! face-crop and thumbnail caches. Done in the engine (the sole DB-handle owner) to avoid the cross-process file-lock
//! race the app hit deleting `fileid.sqlite` right after the engine exited.

use std::sync::Arc;

use crate::util::sync::Mutex;
use fileid_sqlite::Connection;

use crate::ipc::{sink::Sink, EventPayload, IpcEvent, LibraryWiped, Wrap};
use crate::{db, paths};

pub(crate) async fn handle_wipe_library(
    sink: Sink,
    db: Arc<Mutex<Connection>>,
    scan_state: Arc<Mutex<Option<crate::coordinator::ScanCoordinator>>>,
    scan_cancel_requested: Arc<std::sync::atomic::AtomicBool>,
    face_cluster_active: Arc<std::sync::atomic::AtomicBool>,
    deep_analyze_cancel: Arc<std::sync::atomic::AtomicBool>,
    deep_analyze_active: Arc<std::sync::atomic::AtomicBool>,
    restructure_active: Arc<std::sync::atomic::AtomicBool>,
    mutation_gate: Arc<fileid_rt::sync::Mutex<()>>,
) {
    scan_cancel_requested.store(true, std::sync::atomic::Ordering::Release);
    if let Some(coord) = scan_state.lock().clone() {
        coord.request_cancel();
    }
    deep_analyze_cancel.store(true, std::sync::atomic::Ordering::Relaxed);

    let _exclusive = match fileid_rt::time::timeout(
        std::time::Duration::from_secs(10),
        mutation_gate.lock_owned(),
    )
    .await
    {
        Ok(permit) => permit,
        Err(_) => {
            let detail = format!(
                "Timed out waiting for library operations to stop (scan={}, faces={}, deepAnalyze={}, restructure={}). Nothing was wiped.",
                scan_state.lock().is_some(),
                face_cluster_active.load(std::sync::atomic::Ordering::Acquire),
                deep_analyze_active.load(std::sync::atomic::Ordering::Acquire),
                restructure_active.load(std::sync::atomic::Ordering::Acquire),
            );
            fileid_log::warn!("{detail}");
            let message = "FileID is still busy with other work, so nothing was erased. Stop the scan or other jobs, then try again.".to_string();
            sink.send(IpcEvent::now(EventPayload::LibraryWiped(Wrap::new(
                LibraryWiped { ok: false, message: Some(message) },
            ))))
            .await;
            return;
        }
    };

    let wiped = fileid_rt::task::spawn_blocking(move || -> crate::util::error::Result<()> {
        let conn = db.lock();
        db::wipe_all(&conn)
    })
    .await;

    let (ok, message) = match wiped {
        Ok(Ok(())) => {
            // Best-effort and non-fatal: the DB is the source of truth and the next scan regenerates these.
            clear_dir_contents(paths::faces_dir().ok());
            clear_dir_contents(paths::thumbs_dir().ok());
            fileid_log::info!("library wiped in-process");
            (true, None)
        }
        Ok(Err(err)) => {
            fileid_log::warn!(?err, "wipe_all failed");
            (false, Some(format!("{err}")))
        }
        Err(err) => {
            fileid_log::warn!(?err, "wipe_all spawn_blocking failed");
            (false, Some(format!("wipe task failed: {err}")))
        }
    };

    sink.send(IpcEvent::now(EventPayload::LibraryWiped(Wrap::new(
        LibraryWiped { ok, message },
    ))))
    .await;
}

/// Keeps the directory itself so startup `ensure_state_dirs` doesn't have to recreate it.
fn clear_dir_contents(dir: Option<std::path::PathBuf>) {
    let Some(dir) = dir else { return };
    let Ok(entries) = std::fs::read_dir(&dir) else { return };
    for entry in entries.flatten() {
        let path = entry.path();
        let _ = if path.is_dir() {
            std::fs::remove_dir_all(&path)
        } else {
            std::fs::remove_file(&path)
        };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[fileid_rt::test]
    async fn exclusive_gate_times_out_while_a_mutation_is_active() {
        let gate = Arc::new(fileid_rt::sync::Mutex::new(()));
        let read = gate.clone().lock_owned().await;
        let result = fileid_rt::time::timeout(
            std::time::Duration::from_millis(10),
            gate.clone().lock_owned(),
        )
        .await;
        assert!(result.is_err());
        drop(read);
        assert!(fileid_rt::time::timeout(
            std::time::Duration::from_secs(1),
            gate.lock_owned(),
        )
        .await
        .is_ok());
    }
}
