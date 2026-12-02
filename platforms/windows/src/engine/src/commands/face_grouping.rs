//! `acceptFaceGrouping` and `removeFaceGrouping`: the two catalog actions behind the opt-in face grouping card.

use std::sync::Arc;

use anyhow::{bail, Result};
use parking_lot::Mutex;
use rusqlite::Connection;

use super::catalog::response;
use crate::ipc::sink::Sink;
use crate::ipc::{CatalogRequest, CatalogResponse, EventPayload, IpcEvent, Wrap};
use crate::models::face_grouping;

pub const ACCEPT_ACTION: &str = "acceptFaceGrouping";
pub const REMOVE_ACTION: &str = "removeFaceGrouping";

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
            tracing::warn!(?error, "removing face grouping failed");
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
