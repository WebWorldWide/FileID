//! `acceptFaceGrouping` and `removeFaceGrouping`: the two catalog actions behind the opt-in face grouping card.

use std::sync::Arc;

use crate::util::error::{bail, Result};
use crate::util::sync::Mutex;
use rusqlite::Connection;

use super::catalog::response;
use crate::ipc::sink::Sink;
use crate::ipc::{CatalogRequest, CatalogResponse, EventPayload, IpcEvent, Wrap};
use crate::models::face_grouping;

pub use crate::models::face_grouping::REMOVE_ACTION;

pub fn accept(request: &CatalogRequest) -> Result<CatalogResponse> {
    let root = crate::paths::root()?;
    face_grouping::accept(&root)?;
    Ok(response(&request.request_id, "ok", None))
}

pub fn rejection(request_id: &str) -> IpcEvent {
    let message = "Face grouping can't be removed while the library is busy. Stop the scan or other jobs, then try again.";
    reply(response(request_id, "error", Some(message.into())))
}

pub async fn handle_remove(sink: Sink, database: Option<Arc<Mutex<Connection>>>, request: CatalogRequest) {
    let request_id = request.request_id.clone();
    let reply_body = match tokio::task::spawn_blocking(move || remove(database.as_deref())).await {
        Ok(Ok(summary)) => response(&request_id, "ok", Some(summary)),
        Ok(Err(error)) => {
            fileid_log::warn!(?error, "removing face grouping failed");
            response(&request_id, "error", Some(format!("Face grouping wasn't fully removed: {error}")))
        }
        Err(error) => response(&request_id, "error", Some(format!("Face grouping wasn't removed: {error}"))),
    };
    sink.send(reply(reply_body)).await;
}

fn reply(body: CatalogResponse) -> IpcEvent {
    IpcEvent::now(EventPayload::CatalogResponse(Wrap::new(body)))
}

/// The stored face data goes first, in one transaction, so a failure leaves the library as it was; the model files and
/// the acceptance follow, so installing again asks for the note again.
fn remove(database: Option<&Mutex<Connection>>) -> Result<String> {
    let Some(database) = database else { bail!("FileID couldn't open its library. Quit and reopen FileID.") };
    let data = crate::db::face_data::remove_all(&database.lock())?;
    clear_face_crops();
    let files = face_grouping::remove_models()?;
    if let Ok(root) = crate::paths::root() {
        let _ = crate::models::license::revoke(&root, &face_grouping::policy());
    }
    Ok(format!("Removed {} face vectors, {} people and {files} model files.", data.faces, data.people))
}

fn clear_face_crops() {
    let Ok(dir) = crate::paths::faces_dir() else { return };
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    for entry in entries.flatten() {
        let path = entry.path();
        let _ = if path.is_dir() { std::fs::remove_dir_all(&path) } else { std::fs::remove_file(&path) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ipc::sink::Sink;
    use crate::models::{face_grouping, license};

    fn state_root() -> std::path::PathBuf {
        crate::paths::root().unwrap()
    }

    fn request(action: &str) -> CatalogRequest {
        fileid_json::from_value(fileid_json::json!({"requestID": "face-grouping", "action": action})).unwrap()
    }

    fn catalog_item() -> crate::ipc::ModelCatalogItem {
        let memory = crate::commands::models::Memory { total_mb: 16384, available_mb: 12000 };
        let items = crate::commands::models::build(Some("faces"), memory);
        assert_eq!(items.len(), 1);
        items.into_iter().next().unwrap()
    }

    #[test]
    fn the_catalog_offers_face_grouping_with_its_note_until_it_is_accepted() {
        let _serial = face_grouping::ACCEPTANCE_TESTS.lock();
        license::revoke(&state_root(), &face_grouping::policy()).unwrap();
        let item = catalog_item();
        assert_eq!(item.id, "face_grouping");
        assert!(item.terms_required);
        assert_eq!(item.terms_text.as_deref(), Some(face_grouping::TERMS_TEXT));
        assert_eq!(item.terms_accepted, Some(false));
        accept(&request(face_grouping::ACCEPT_ACTION)).unwrap();
        assert_eq!(catalog_item().terms_accepted, Some(true));
        license::revoke(&state_root(), &face_grouping::policy()).unwrap();
    }

    #[test]
    fn face_grouping_is_in_the_unfiltered_catalog_and_missing_from_the_vision_list() {
        let memory = crate::commands::models::Memory { total_mb: 16384, available_mb: 12000 };
        assert!(crate::commands::models::build(None, memory).iter().any(|item| item.id == "face_grouping"));
        assert!(crate::commands::models::build(Some("vision"), memory).iter().all(|item| item.id != "face_grouping"));
    }

    #[test]
    fn accepting_is_what_unlocks_the_face_model_downloads() {
        let _serial = face_grouping::ACCEPTANCE_TESTS.lock();
        let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
        license::revoke(&state_root(), &face_grouping::policy()).unwrap();
        let (sink, mut events) = Sink::channel_for_test(8);
        runtime.block_on(crate::commands::prewarm::handle_prewarm_model(sink, "arcface".into(), crate::downloader::build_shared_client().unwrap()));
        let refusal = events.try_recv().expect("the refusal");
        let EventPayload::Error(error) = refusal.payload else { panic!("an error event") };
        assert_eq!(error.inner.kind, "model_license_not_accepted");
        assert_eq!(error.inner.model_kind.as_deref(), Some("arcface"));
        assert!(events.try_recv().is_err(), "nothing started downloading");

        for kind in ["arcface", "yunet_sface", "face_mesh", "face_grouping"] {
            assert!(crate::commands::prewarm::face_grouping_refused(kind), "{kind}");
        }
        assert!(!crate::commands::prewarm::face_grouping_refused("mobileclip_s2"));

        accept(&request(face_grouping::ACCEPT_ACTION)).unwrap();
        for kind in ["arcface", "yunet_sface", "face_mesh", "face_grouping"] {
            assert!(!crate::commands::prewarm::face_grouping_refused(kind), "{kind} after accepting");
        }
        license::revoke(&state_root(), &face_grouping::policy()).unwrap();
    }

    #[test]
    fn an_existing_install_stays_opted_in_and_is_offered_the_note_once() {
        let _serial = face_grouping::ACCEPTANCE_TESTS.lock();
        license::revoke(&state_root(), &face_grouping::policy()).unwrap();
        let library = library_with_faces();
        face_grouping::PRETEND_INSTALLED.store(true, std::sync::atomic::Ordering::Relaxed);

        let before = catalog_item();
        assert!(before.installed, "the models an earlier version installed still count as installed");
        assert_eq!(before.terms_accepted, Some(false), "the note has not been shown yet, so the app asks Keep or Remove");
        assert!(face_grouping::installed(), "scans keep extracting faces meanwhile");
        let rows: i64 = library.lock().query_row("SELECT COUNT(*) FROM face_prints", [], |row| row.get(0)).unwrap();
        assert_eq!(rows, 1, "no face data is touched before the user chooses");

        accept(&request(face_grouping::ACCEPT_ACTION)).unwrap();
        let kept = catalog_item();
        assert_eq!((kept.installed, kept.terms_accepted), (true, Some(true)), "Keep records the acceptance and nothing else");
        assert!(!crate::commands::prewarm::face_grouping_refused("arcface"));

        let summary = remove(Some(&library)).unwrap();
        assert!(summary.contains("1 face vectors"), "{summary}");
        face_grouping::PRETEND_INSTALLED.store(false, std::sync::atomic::Ordering::Relaxed);
        let removed = catalog_item();
        assert_eq!((removed.installed, removed.terms_accepted), (false, Some(false)), "Remove face data returns to the opt-in card");
    }

    fn library_with_faces() -> Mutex<Connection> {
        let conn = crate::db::test_support::memory_db();
        conn.execute_batch(
            "INSERT INTO files (id, path_text, path_hash, size_bytes, scanned_at, kind, extension, has_faces) VALUES (1, '/lib/a.jpg', 1, 1, 0, 'image', 'jpg', 1); \
             INSERT INTO tags (file_id, tag, source) VALUES (1, 'beach', 'auto'); \
             INSERT INTO persons (id, name, file_count, created_at) VALUES (1, 'Kim', 1, 0); \
             INSERT INTO face_prints (id, file_id, person_id, print_data, bbox) VALUES (1, 1, 1, x'00', '0,0,1,1');",
        )
        .unwrap();
        Mutex::new(conn)
    }

    #[test]
    fn removing_deletes_the_face_data_and_the_acceptance_and_keeps_the_library() {
        let _serial = face_grouping::ACCEPTANCE_TESTS.lock();
        let library = library_with_faces();
        face_grouping::accept(&state_root()).unwrap();
        let summary = remove(Some(&library)).unwrap();
        assert!(summary.starts_with("Removed 1 face vectors, 1 people"), "{summary}");
        let conn = library.lock();
        let count = |sql: &str| -> i64 { conn.query_row(sql, [], |row| row.get(0)).unwrap() };
        assert_eq!(count("SELECT COUNT(*) FROM face_prints"), 0);
        assert_eq!(count("SELECT COUNT(*) FROM persons"), 0);
        assert_eq!(count("SELECT COUNT(*) FROM files"), 1);
        assert_eq!(count("SELECT COUNT(*) FROM tags"), 1);
        assert!(!face_grouping::accepted(&state_root()), "installing again asks for the note again");
    }

    #[test]
    fn removing_without_a_library_says_so_and_changes_nothing() {
        let error = remove(None).unwrap_err().to_string();
        assert!(error.contains("couldn't open its library"), "{error}");
    }

    #[test]
    fn removal_deletes_model_files_in_both_layouts() {
        let _serial = face_grouping::ACCEPTANCE_TESTS.lock();
        let crate::models::registry::LookupResult::Found(model) = crate::models::registry::lookup_full("arcface") else { panic!("arcface resolves") };
        for file in &model.files {
            std::fs::create_dir_all(file.dest.parent().unwrap()).unwrap();
            std::fs::write(&file.dest, b"weights").unwrap();
        }
        let removed = face_grouping::remove_models().unwrap();
        assert_eq!(removed, model.files.len());
        assert!(model.files.iter().all(|file| !file.dest.exists()));
        assert_eq!(face_grouping::remove_models().unwrap(), 0, "nothing left is not an error");
    }
}
