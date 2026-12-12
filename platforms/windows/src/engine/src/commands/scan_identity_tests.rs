//! Rescan identity: a file that was renamed keeps its row (id, tags, people) and a copy made beside it is a new file, whatever order the walk and the writer meet them in.

use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::sync::Arc;

use super::scan::handle_start_scan;
use crate::ipc::{self, sink::Sink};
use crate::util::sync::Mutex;
use fileid_sqlite::Connection;

const ORIGINALS: usize = 48;

fn folder(tag: &str) -> PathBuf {
    let folder = std::env::temp_dir().join(format!("fileid-identity-{tag}-{}-{}", std::process::id(), crate::util::uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&folder).unwrap();
    // The engine stores the plain long form; on Windows canonicalize adds `\\?\` (and expands 8.3 names).
    crate::util::path_safety::strip_extended_length(&folder.canonicalize().unwrap())
}

async fn scan(folder: &Path, db: &Arc<Mutex<Connection>>, rescan: bool) {
    let (sink, _events) = Sink::channel_for_test(65_536);
    let payload = ipc::StartScanPayload {
        root_path: folder.to_string_lossy().into_owned(),
        root_bookmark: None,
        root_display: None,
        rescan,
        excluded_paths: None,
    };
    assert!(handle_start_scan(sink, db.clone(), Arc::new(Mutex::new(None)), payload, Arc::new(AtomicBool::new(false)), None, None).await);
}

fn id_at(db: &Arc<Mutex<Connection>>, path: &Path) -> Option<i64> {
    db.lock()
        .query_row("SELECT id FROM files WHERE path_text = ?1 AND failed = 0", [path.to_string_lossy()], |row| row.get(0))
        .ok()
}

fn user_tags(db: &Arc<Mutex<Connection>>, id: i64) -> Vec<String> {
    let conn = db.lock();
    let mut stmt = conn.prepare("SELECT tag FROM tags WHERE file_id = ?1 AND source = 'user' ORDER BY tag").unwrap();
    stmt.query_map([id], |row| row.get(0)).unwrap().map(Result::unwrap).collect()
}

fn active_rows(db: &Arc<Mutex<Connection>>) -> i64 {
    db.lock().query_row("SELECT COUNT(*) FROM files WHERE failed = 0", [], |row| row.get(0)).unwrap()
}

/// Scans `ORIGINALS` files, tags each, runs `change` on each, rescans once (forced when `rescan`), and returns the original ids.
async fn scan_change_rescan(tag: &str, rescan: bool, change: impl Fn(&Path, usize)) -> (PathBuf, Arc<Mutex<Connection>>, Vec<i64>) {
    let folder = folder(tag);
    for i in 0..ORIGINALS {
        std::fs::write(folder.join(format!("photo-{i}.txt")), format!("the original bytes of file number {i}\n")).unwrap();
    }
    let db = Arc::new(Mutex::new(crate::db::test_support::memory_db()));
    scan(&folder, &db, false).await;
    let mut ids = Vec::new();
    for i in 0..ORIGINALS {
        let id = id_at(&db, &folder.join(format!("photo-{i}.txt"))).expect("first scan catalogued the original");
        db.lock()
            .execute("INSERT INTO tags (file_id, tag, source) VALUES (?1, ?2, 'user')", fileid_sqlite::params![id, format!("named-{i}")])
            .unwrap();
        ids.push(id);
    }
    for i in 0..ORIGINALS {
        change(&folder, i);
    }
    scan(&folder, &db, rescan).await;
    (folder, db, ids)
}

fn assert_renamed_original_kept_identity(db: &Arc<Mutex<Connection>>, ids: &[i64], renamed: impl Fn(usize) -> PathBuf, copy: impl Fn(usize) -> PathBuf) {
    for (i, id) in ids.iter().enumerate() {
        let renamed = renamed(i);
        let copy = copy(i);
        assert_eq!(id_at(db, &renamed), Some(*id), "the renamed original {} keeps its row", renamed.display());
        assert_eq!(user_tags(db, *id), [format!("named-{i}")], "and its tags");
        let copy_id = id_at(db, &copy).unwrap_or_else(|| panic!("the copy {} is in the library after one rescan", copy.display()));
        assert_ne!(copy_id, *id);
        assert!(user_tags(db, copy_id).is_empty(), "the copy takes none of the original's tags");
    }
}

async fn a_copy_then_a_rename_before_a_rescan_leaves_the_original_its_row(rescan: bool) {
    let (folder, db, ids) = scan_change_rescan(&format!("copy-rename-{rescan}"), rescan, |folder, i| {
        std::fs::copy(folder.join(format!("photo-{i}.txt")), folder.join(format!("a-copy-{i}.txt"))).unwrap();
        std::fs::rename(folder.join(format!("photo-{i}.txt")), folder.join(format!("renamed-{i}.txt"))).unwrap();
    })
    .await;
    assert_renamed_original_kept_identity(&db, &ids, |i| folder.join(format!("renamed-{i}.txt")), |i| folder.join(format!("a-copy-{i}.txt")));
    assert_eq!(active_rows(&db), 2 * ORIGINALS as i64);
    let _ = std::fs::remove_dir_all(&folder);
}

async fn a_copy_then_a_move_to_another_folder_leaves_the_original_its_row(rescan: bool) {
    let (folder, db, ids) = scan_change_rescan(&format!("copy-move-{rescan}"), rescan, |folder, i| {
        std::fs::create_dir_all(folder.join("zz-moved")).unwrap();
        std::fs::copy(folder.join(format!("photo-{i}.txt")), folder.join(format!("photo-copy-{i}.txt"))).unwrap();
        std::fs::rename(folder.join(format!("photo-{i}.txt")), folder.join("zz-moved").join(format!("photo-{i}.txt"))).unwrap();
    })
    .await;
    assert_renamed_original_kept_identity(&db, &ids, |i| folder.join("zz-moved").join(format!("photo-{i}.txt")), |i| folder.join(format!("photo-copy-{i}.txt")));
    assert_eq!(active_rows(&db), 2 * ORIGINALS as i64);
    let _ = std::fs::remove_dir_all(&folder);
}

async fn a_copy_whose_original_was_deleted_is_the_moved_file(rescan: bool) {
    let (folder, db, ids) = scan_change_rescan(&format!("copy-delete-{rescan}"), rescan, |folder, i| {
        std::fs::copy(folder.join(format!("photo-{i}.txt")), folder.join(format!("moved-by-copy-{i}.txt"))).unwrap();
        std::fs::remove_file(folder.join(format!("photo-{i}.txt"))).unwrap();
    })
    .await;
    for (i, id) in ids.iter().enumerate() {
        assert_eq!(id_at(&db, &folder.join(format!("moved-by-copy-{i}.txt"))), Some(*id), "copy plus delete is a move");
        assert_eq!(user_tags(&db, *id), [format!("named-{i}")]);
    }
    assert_eq!(active_rows(&db), ORIGINALS as i64);
    let _ = std::fs::remove_dir_all(&folder);
}

#[cfg(unix)]
async fn a_hard_link_is_a_second_file_and_the_original_keeps_its_row(rescan: bool) {
    let (folder, db, ids) = scan_change_rescan(&format!("hardlink-{rescan}"), rescan, |folder, i| {
        std::fs::hard_link(folder.join(format!("photo-{i}.txt")), folder.join(format!("a-link-{i}.txt"))).unwrap();
    })
    .await;
    assert_renamed_original_kept_identity(&db, &ids, |i| folder.join(format!("photo-{i}.txt")), |i| folder.join(format!("a-link-{i}.txt")));
    let _ = std::fs::remove_dir_all(&folder);
}

#[cfg(unix)]
async fn a_hard_link_then_a_rename_leaves_the_original_its_row(rescan: bool) {
    let (folder, db, ids) = scan_change_rescan(&format!("hardlink-rename-{rescan}"), rescan, |folder, i| {
        std::fs::hard_link(folder.join(format!("photo-{i}.txt")), folder.join(format!("a-link-{i}.txt"))).unwrap();
        std::fs::rename(folder.join(format!("photo-{i}.txt")), folder.join(format!("renamed-{i}.txt"))).unwrap();
    })
    .await;
    for (i, id) in ids.iter().enumerate() {
        let renamed = id_at(&db, &folder.join(format!("renamed-{i}.txt")));
        let link = id_at(&db, &folder.join(format!("a-link-{i}.txt")));
        assert!(renamed.is_some() && link.is_some(), "both names are in the library");
        assert_ne!(renamed, link);
        assert!(renamed == Some(*id) || link == Some(*id), "one of the two names keeps the row");
        assert_eq!(user_tags(&db, *id), [format!("named-{i}")]);
    }
    assert_eq!(active_rows(&db), 2 * ORIGINALS as i64);
    let _ = std::fs::remove_dir_all(&folder);
}

async fn a_case_only_rename_keeps_the_row(rescan: bool) {
    let (folder, db, ids) = scan_change_rescan(&format!("case-rename-{rescan}"), rescan, |folder, i| {
        let from = folder.join(format!("photo-{i}.txt"));
        let via = folder.join(format!("photo-{i}.tmp-case"));
        std::fs::rename(&from, &via).unwrap();
        std::fs::rename(&via, folder.join(format!("PHOTO-{i}.txt"))).unwrap();
    })
    .await;
    for (i, id) in ids.iter().enumerate() {
        assert_eq!(id_at(&db, &folder.join(format!("PHOTO-{i}.txt"))), Some(*id), "a case-only rename keeps the row");
        assert_eq!(user_tags(&db, *id), [format!("named-{i}")]);
    }
    assert_eq!(active_rows(&db), ORIGINALS as i64);
    let _ = std::fs::remove_dir_all(&folder);
}

async fn a_direct_case_only_rename_keeps_the_row(rescan: bool) {
    let (folder, db, ids) = scan_change_rescan(&format!("case-direct-{rescan}"), rescan, |folder, i| {
        std::fs::rename(folder.join(format!("photo-{i}.txt")), folder.join(format!("Photo-{i}.txt"))).unwrap();
    })
    .await;
    for (i, id) in ids.iter().enumerate() {
        assert_eq!(id_at(&db, &folder.join(format!("Photo-{i}.txt"))), Some(*id), "a case-only rename keeps the row");
        assert_eq!(user_tags(&db, *id), [format!("named-{i}")]);
    }
    assert_eq!(active_rows(&db), ORIGINALS as i64);
    let _ = std::fs::remove_dir_all(&folder);
}

/// Incremental rescans: unchanged files are skipped and a moved file's row is re-bound without reading it.
mod incremental {
    #[fileid_rt::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_copy_then_a_rename_before_a_rescan_leaves_the_original_its_row() {
        super::a_copy_then_a_rename_before_a_rescan_leaves_the_original_its_row(false).await;
    }

    #[fileid_rt::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_copy_then_a_move_to_another_folder_leaves_the_original_its_row() {
        super::a_copy_then_a_move_to_another_folder_leaves_the_original_its_row(false).await;
    }

    #[fileid_rt::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_copy_whose_original_was_deleted_is_the_moved_file() {
        super::a_copy_whose_original_was_deleted_is_the_moved_file(false).await;
    }

    #[cfg(unix)]
    #[fileid_rt::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_hard_link_is_a_second_file_and_the_original_keeps_its_row() {
        super::a_hard_link_is_a_second_file_and_the_original_keeps_its_row(false).await;
    }

    #[cfg(unix)]
    #[fileid_rt::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_hard_link_then_a_rename_leaves_the_original_its_row() {
        super::a_hard_link_then_a_rename_leaves_the_original_its_row(false).await;
    }

    #[fileid_rt::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_case_only_rename_keeps_the_row() {
        super::a_case_only_rename_keeps_the_row(false).await;
    }

    #[fileid_rt::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_direct_case_only_rename_keeps_the_row() {
        super::a_direct_case_only_rename_keeps_the_row(false).await;
    }
}

/// Forced rescans: every file is analysed again, and moved rows are still claimed by the file that moved.
mod forced {
    #[fileid_rt::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_copy_then_a_rename_before_a_rescan_leaves_the_original_its_row() {
        super::a_copy_then_a_rename_before_a_rescan_leaves_the_original_its_row(true).await;
    }

    #[fileid_rt::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_copy_then_a_move_to_another_folder_leaves_the_original_its_row() {
        super::a_copy_then_a_move_to_another_folder_leaves_the_original_its_row(true).await;
    }

    #[fileid_rt::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_copy_whose_original_was_deleted_is_the_moved_file() {
        super::a_copy_whose_original_was_deleted_is_the_moved_file(true).await;
    }

    #[cfg(unix)]
    #[fileid_rt::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_hard_link_is_a_second_file_and_the_original_keeps_its_row() {
        super::a_hard_link_is_a_second_file_and_the_original_keeps_its_row(true).await;
    }

    #[cfg(unix)]
    #[fileid_rt::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_hard_link_then_a_rename_leaves_the_original_its_row() {
        super::a_hard_link_then_a_rename_leaves_the_original_its_row(true).await;
    }

    #[fileid_rt::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_case_only_rename_keeps_the_row() {
        super::a_case_only_rename_keeps_the_row(true).await;
    }

    #[fileid_rt::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_direct_case_only_rename_keeps_the_row() {
        super::a_direct_case_only_rename_keeps_the_row(true).await;
    }
}
