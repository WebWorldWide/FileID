//! Corrects copy dates to EXIF capture times, once per library folder.

use crate::util::hex;
use std::path::{Path, PathBuf};

use anyhow::Result;
use parking_lot::Mutex;
use rusqlite::{params, Connection};
use sha2::Digest;

use crate::scan_session::{prefix_upper_bound, root_descendant_prefix};

const VERSION: &str = "v4";
const READ_CHUNK: usize = 200;

pub(crate) fn marker(state_dir: &Path, root: &Path) -> PathBuf {
    let root = root.to_string_lossy();
    let digest = sha2::Sha256::digest(root.trim_end_matches(['/', '\\']).as_bytes());
    state_dir.join(format!("capture-dates-{VERSION}")).join(hex::encode(&digest[..16]))
}

/// True when the catalog already has rows under `root`, i.e. a scan of it could
/// skip files whose stored date predates EXIF capture times.
pub(crate) fn catalog_has_rows(conn: &Connection, root: &Path) -> bool {
    let lo = root_descendant_prefix(root);
    match prefix_upper_bound(&lo) {
        Some(hi) => conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM files WHERE path_text >= ?1 AND path_text < ?2)",
            params![lo, hi],
            |row| row.get(0),
        ),
        None => conn.query_row("SELECT EXISTS(SELECT 1 FROM files WHERE path_text >= ?1)", [lo], |row| row.get(0)),
    }
    .unwrap_or(true)
}

/// A folder is checked once. The catalog remembers it, so a catalog moved or restored without its state folder is not
/// read through again; the marker file is what earlier versions left, and a folder they checked is recorded in the
/// catalog from it here.
pub(crate) fn is_done(conn: &Connection, state_dir: &Path, root: &Path) -> bool {
    let recorded: Option<String> = conn
        .query_row("SELECT capture_dates_checked FROM library_roots WHERE path = ?1", [root.to_string_lossy()], |row| row.get(0))
        .unwrap_or(None);
    if recorded.as_deref() == Some(VERSION) {
        return true;
    }
    let marked = marker(state_dir, root).exists();
    if marked {
        record_in_catalog(conn, root);
    }
    marked
}

fn record_in_catalog(conn: &Connection, root: &Path) {
    let recorded = conn.execute(
        "UPDATE library_roots SET capture_dates_checked = ?1 WHERE path = ?2",
        params![VERSION, root.to_string_lossy()],
    );
    if let Err(error) = recorded {
        tracing::warn!(%error, "could not record the capture-date backfill in the catalog");
    }
}

pub(crate) fn mark_done(conn: &Connection, state_dir: &Path, root: &Path) {
    record_in_catalog(conn, root);
    let mark = marker(state_dir, root);
    let written = mark.parent().map_or(Ok(()), std::fs::create_dir_all).and_then(|()| std::fs::write(&mark, b""));
    if let Err(error) = written {
        tracing::warn!(%error, "could not record the capture-date backfill marker");
    }
}

const READ_THREADS: usize = 4;

fn progress_path(state_dir: &Path, root: &Path) -> PathBuf {
    let mut path = marker(state_dir, root).into_os_string();
    path.push(".progress");
    PathBuf::from(path)
}

/// The last photo id a pass checked, so a cancelled pass resumes there instead of reading every file again.
fn saved_progress(path: &Path) -> i64 {
    std::fs::read_to_string(path).ok().and_then(|text| text.trim().parse().ok()).unwrap_or(0)
}

fn save_progress(path: &Path, checked_to: i64) {
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let _ = std::fs::write(path, checked_to.to_string());
}

/// Files are read with no database lock held, a few at a time; the writer is taken per chunk, so a cancel keeps
/// every fix already written and only the marker (written when the whole folder was checked) waits for the next scan.
#[cfg(test)]
pub(crate) fn run_if_needed(database: &Mutex<Connection>, state_dir: &Path, root: &Path, cancelled: &(dyn Fn() -> bool + Sync)) -> usize {
    run_reporting(database, state_dir, root, cancelled, &|_| {})
}

pub(crate) fn run_reporting(
    database: &Mutex<Connection>,
    state_dir: &Path,
    root: &Path,
    cancelled: &(dyn Fn() -> bool + Sync),
    progress: &(dyn Fn(super::catch_up::Progress) + Sync),
) -> usize {
    run_chunked(database, state_dir, root, cancelled, progress, READ_CHUNK)
}

fn run_chunked(
    database: &Mutex<Connection>,
    state_dir: &Path,
    root: &Path,
    cancelled: &(dyn Fn() -> bool + Sync),
    progress: &(dyn Fn(super::catch_up::Progress) + Sync),
    read_chunk: usize,
) -> usize {
    use super::catch_up::Progress;
    use rayon::prelude::*;
    if is_done(&database.lock(), state_dir, root) {
        return 0;
    }
    let resume_file = progress_path(state_dir, root);
    let resume = saved_progress(&resume_file);
    let photos = match photos_under(database, root) {
        Ok(photos) => photos,
        Err(error) => {
            tracing::warn!(%error, "capture-date backfill could not list photos");
            return 0;
        }
    };
    progress(Progress::Total(photos.len() as u64));
    let skipped = photos.partition_point(|photo| photo.0 <= resume);
    if skipped > 0 {
        progress(Progress::Advance(skipped as u64));
    }
    let pool = rayon::ThreadPoolBuilder::new().num_threads(READ_THREADS).thread_name(|index| format!("capture-dates-{index}")).build();
    let mut fixed = 0;
    for chunk in photos[skipped..].chunks(read_chunk) {
        if cancelled() {
            return fixed;
        }
        let check = |(id, path, stored, kind): &(i64, String, Option<f64>, String)| {
            if cancelled() {
                return None;
            }
            let path = Path::new(path);
            let readable_here = std::fs::metadata(path).is_ok_and(|metadata| !super::discovery::is_online_only(&metadata));
            let captured = readable_here
                .then(|| match kind.as_str() {
                    "video" => crate::util::video_creation_date::container_creation_unix(path),
                    _ => super::tagging::capture_time_from_head(path),
                })
                .flatten()?;
            stored.is_none_or(|stored| (stored - captured).abs() > 1.0).then_some((*id, captured))
        };
        let fixes: Vec<(i64, f64)> = match &pool {
            Ok(pool) => pool.install(|| chunk.par_iter().filter_map(check).collect()),
            Err(_) => chunk.iter().filter_map(check).collect(),
        };
        if let Err(error) = write_chunk(&mut database.lock(), &fixes) {
            tracing::warn!(%error, "capture-date backfill could not update the catalog; retrying next scan");
            return fixed;
        }
        fixed += fixes.len();
        if cancelled() {
            return fixed;
        }
        save_progress(&resume_file, chunk.last().map_or(resume, |photo| photo.0));
        progress(Progress::Advance(chunk.len() as u64));
    }
    mark_done(&database.lock(), state_dir, root);
    let _ = std::fs::remove_file(&resume_file);
    tracing::info!(checked = photos.len(), fixed, "capture dates backfilled");
    fixed
}

fn photos_under(database: &Mutex<Connection>, root: &Path) -> Result<Vec<(i64, String, Option<f64>, String)>> {
    let path = database.lock().path().filter(|path| !path.is_empty()).map(PathBuf::from);
    match path {
        Some(path) => query_photos(&crate::db::open_read(&path)?, root),
        None => query_photos(&database.lock(), root),
    }
}

fn query_photos(conn: &Connection, root: &Path) -> Result<Vec<(i64, String, Option<f64>, String)>> {
    let lo = root_descendant_prefix(root);
    let hi = prefix_upper_bound(&lo).unwrap_or_else(|| char::MAX.to_string());
    let mut statement = conn.prepare(
        "SELECT id, path_text, created_at, kind FROM files \
         WHERE kind IN ('image', 'video') AND failed = 0 AND path_text >= ?1 AND path_text < ?2 ORDER BY id",
    )?;
    let rows = statement
        .query_map(params![lo, hi], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(rows)
}

fn write_chunk(conn: &mut Connection, chunk: &[(i64, f64)]) -> rusqlite::Result<()> {
    let tx = conn.transaction()?;
    {
        let mut update = tx.prepare_cached("UPDATE files SET created_at = ?1 WHERE id = ?2")?;
        for (id, captured) in chunk {
            update.execute(params![captured, id])?;
        }
    }
    tx.commit()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn jpeg_taken_at(text: &str, offset: &str, subsec: &str) -> Vec<u8> {
        let ascii = |tag: u16, value: &str| {
            let mut bytes = value.as_bytes().to_vec();
            bytes.push(0);
            (tag, bytes)
        };
        let fields = [ascii(0x9003, text), ascii(0x9011, offset), ascii(0x9291, subsec)];
        let mut tiff = b"II\x2A\x00\x08\x00\x00\x00".to_vec();
        tiff.extend_from_slice(&1u16.to_le_bytes());
        tiff.extend_from_slice(&[0x69, 0x87, 4, 0, 1, 0, 0, 0]);
        tiff.extend_from_slice(&26u32.to_le_bytes());
        tiff.extend_from_slice(&0u32.to_le_bytes());
        let data_at = 26 + 2 + fields.len() * 12 + 4;
        let mut data = Vec::new();
        tiff.extend_from_slice(&(fields.len() as u16).to_le_bytes());
        for (tag, value) in &fields {
            tiff.extend_from_slice(&tag.to_le_bytes());
            tiff.extend_from_slice(&2u16.to_le_bytes());
            tiff.extend_from_slice(&(value.len() as u32).to_le_bytes());
            if value.len() <= 4 {
                let mut inline = value.clone();
                inline.resize(4, 0);
                tiff.extend_from_slice(&inline);
            } else {
                tiff.extend_from_slice(&((data_at + data.len()) as u32).to_le_bytes());
                data.extend_from_slice(value);
            }
        }
        tiff.extend_from_slice(&0u32.to_le_bytes());
        tiff.extend_from_slice(&data);

        let mut encoded = std::io::Cursor::new(Vec::new());
        image::RgbImage::from_pixel(8, 8, image::Rgb([90, 140, 200]))
            .write_to(&mut encoded, image::ImageFormat::Jpeg)
            .unwrap();
        let encoded = encoded.into_inner();
        let mut out = vec![0xFF, 0xD8, 0xFF, 0xE1];
        out.extend_from_slice(&((tiff.len() + 8) as u16).to_be_bytes());
        out.extend_from_slice(b"Exif\0\0");
        out.extend_from_slice(&tiff);
        out.extend_from_slice(&encoded[2..]);
        out
    }

    #[test]
    fn a_cancelled_backfill_keeps_the_fixes_already_written_and_reports_progress() {
        let scratch = std::env::temp_dir().join(format!("fileid-capture-dates-{}", crate::util::uuid::Uuid::new_v4()));
        let (root, state) = (scratch.join("Library"), scratch.join("state"));
        std::fs::create_dir_all(&root).unwrap();
        let conn = crate::db::test_support::memory_db();
        for id in 1..=4 {
            let path = root.join(format!("{id}.jpg"));
            std::fs::write(&path, jpeg_taken_at("2019:07:04 12:00:00", "+00:00", "")).unwrap();
            conn.execute(
                "INSERT INTO files(id,path_text,path_hash,size_bytes,scanned_at,kind,extension,created_at) VALUES(?1,?2,?1,1,0,'image','jpg',1700000000)",
                params![id, path.to_str().unwrap()],
            )
            .unwrap();
        }
        let database = Mutex::new(conn);
        let advanced = std::sync::atomic::AtomicU64::new(0);
        let total = std::sync::atomic::AtomicU64::new(0);
        let progress = |event: super::super::catch_up::Progress| match event {
            super::super::catch_up::Progress::Total(count) => total.store(count, std::sync::atomic::Ordering::SeqCst),
            super::super::catch_up::Progress::Advance(count) => {
                advanced.fetch_add(count, std::sync::atomic::Ordering::SeqCst);
            }
        };
        let cancelled = || advanced.load(std::sync::atomic::Ordering::SeqCst) >= 2;
        assert_eq!(run_chunked(&database, &state, &root, &cancelled, &progress, 2), 2);
        assert_eq!(total.load(std::sync::atomic::Ordering::SeqCst), 4);
        let fixed: i64 =
            database.lock().query_row("SELECT COUNT(*) FROM files WHERE created_at < 1600000000", [], |row| row.get(0)).unwrap();
        assert_eq!(fixed, 2);
        assert!(!marker(&state, &root).exists(), "a stopped pass is finished by the next scan");
        advanced.store(0, std::sync::atomic::Ordering::SeqCst);
        assert_eq!(run_chunked(&database, &state, &root, &|| false, &progress, 2), 2);
        assert_eq!(advanced.load(std::sync::atomic::Ordering::SeqCst), 4);
        assert!(marker(&state, &root).exists());
        std::fs::remove_dir_all(scratch).unwrap();
    }

    #[test]
    fn a_folder_checked_by_an_older_backfill_version_is_checked_again() {
        let scratch = std::env::temp_dir().join(format!("fileid-capture-dates-{}", crate::util::uuid::Uuid::new_v4()));
        let (root, state) = (scratch.join("Library"), scratch.join("state"));
        std::fs::create_dir_all(&root).unwrap();
        let clip = root.join("clip.mp4");
        std::fs::write(&clip, crate::util::video_creation_date::tests::synthetic_mp4(1_791_128_655)).unwrap();
        let conn = crate::db::test_support::memory_db();
        conn.execute(
            "INSERT INTO files(id,path_text,path_hash,size_bytes,scanned_at,kind,extension,created_at) VALUES(1,?1,1,1,0,'video','mp4',1700000000)",
            params![clip.to_str().unwrap()],
        )
        .unwrap();
        let database = Mutex::new(conn);
        for version in ["v2", "v3"] {
            let old = state.join(format!("capture-dates-{version}")).join(marker(&state, &root).file_name().unwrap());
            std::fs::create_dir_all(old.parent().unwrap()).unwrap();
            std::fs::write(&old, b"").unwrap();
        }
        assert_eq!(run_if_needed(&database, &state, &root, &|| false), 1);
        std::fs::remove_dir_all(scratch).unwrap();
    }

    #[test]
    fn copy_dates_on_photos_and_videos_are_replaced_by_capture_times_once_per_folder() {
        let scratch = std::env::temp_dir().join(format!("fileid-capture-dates-{}", crate::util::uuid::Uuid::new_v4()));
        let (root, state) = (scratch.join("Library"), scratch.join("state"));
        std::fs::create_dir_all(&root).unwrap();
        let dated = root.join("dated.jpg");
        let plain = root.join("plain.jpg");
        let close = root.join("close.jpg");
        std::fs::write(&dated, jpeg_taken_at("2019:07:04 12:00:00", "+00:00", "25")).unwrap();
        std::fs::write(&close, jpeg_taken_at("2019:07:04 12:00:00", "+00:00", "")).unwrap();
        let mut encoded = std::io::Cursor::new(Vec::new());
        image::RgbImage::from_pixel(8, 8, image::Rgb([1, 2, 3])).write_to(&mut encoded, image::ImageFormat::Jpeg).unwrap();
        std::fs::write(&plain, encoded.into_inner()).unwrap();
        let clip = root.join("clip.mp4");
        std::fs::write(&clip, crate::util::video_creation_date::tests::synthetic_mp4(1_791_128_655)).unwrap();
        let outside = scratch.join("Elsewhere.jpg");
        std::fs::write(&outside, jpeg_taken_at("2019:07:04 12:00:00", "+00:00", "")).unwrap();

        let conn = crate::db::test_support::memory_db();
        for (id, path, created, kind) in [
            (1, &dated, 1_700_000_000.0, "image"),
            (2, &plain, 1_700_000_000.0, "image"),
            (3, &close, 1_562_241_600.5, "image"),
            (4, &outside, 1_700_000_000.0, "image"),
            (5, &clip, 1_795_118_879.0, "video"),
        ] {
            conn.execute(
                "INSERT INTO files(id,path_text,path_hash,size_bytes,scanned_at,kind,extension,created_at) VALUES(?1,?2,?1,1,0,?4,'jpg',?3)",
                params![id, path.to_str().unwrap(), created, kind],
            )
            .unwrap();
        }
        assert!(catalog_has_rows(&conn, &root));
        assert!(!catalog_has_rows(&conn, &scratch.join("Empty")));
        let database = Mutex::new(conn);

        assert_eq!(run_if_needed(&database, &state, &root, &|| true), 0, "a cancelled pass changes nothing");
        assert!(!marker(&state, &root).exists());
        assert_eq!(run_if_needed(&database, &state, &root, &|| false), 2);
        assert!(!progress_path(&state, &root).exists(), "a finished pass leaves no progress file");
        let stored: Vec<f64> = {
            let conn = database.lock();
            let mut statement = conn.prepare("SELECT created_at FROM files ORDER BY id").unwrap();
            statement.query_map([], |row| row.get(0)).unwrap().collect::<rusqlite::Result<_>>().unwrap()
        };
        assert_eq!(stored, [1_562_241_600.25, 1_700_000_000.0, 1_562_241_600.5, 1_700_000_000.0, 1_791_128_655.0]);
        assert!(marker(&state, &root).exists());
        assert_eq!(marker(&state, &root), marker(&state, &root.join("")));

        database.lock().execute("UPDATE files SET created_at = 1700000000 WHERE id = 1", []).unwrap();
        assert_eq!(run_if_needed(&database, &state, &root, &|| false), 0, "the marker keeps it to one pass per folder");
        mark_done(&database.lock(), &state, &scratch);
        assert!(marker(&state, &scratch).exists());
        std::fs::remove_dir_all(scratch).unwrap();
    }

    #[test]
    fn a_catalog_opened_with_its_state_folder_records_the_old_marker_and_does_no_rework() {
        let scratch = std::env::temp_dir().join(format!("fileid-capture-dates-{}", crate::util::uuid::Uuid::new_v4()));
        let (root, state, elsewhere) = (scratch.join("Library"), scratch.join("state"), scratch.join("elsewhere"));
        std::fs::create_dir_all(&root).unwrap();
        let path = root.join("1.jpg");
        std::fs::write(&path, jpeg_taken_at("2019:07:04 12:00:00", "+00:00", "")).unwrap();
        let conn = crate::db::test_support::memory_db();
        conn.execute(
            "INSERT INTO files(id,path_text,path_hash,size_bytes,scanned_at,kind,extension,created_at) VALUES(1,?1,1,1,0,'image','jpg',1700000000)",
            params![path.to_str().unwrap()],
        )
        .unwrap();
        conn.execute("INSERT INTO library_roots(path,display,kind,added_at) VALUES(?1,?1,'internal',0)", params![root.to_string_lossy()]).unwrap();
        let marker_file = marker(&state, &root);
        std::fs::create_dir_all(marker_file.parent().unwrap()).unwrap();
        std::fs::write(&marker_file, b"").unwrap();
        let recorded = |conn: &Connection| -> Option<String> {
            conn.query_row("SELECT capture_dates_checked FROM library_roots", [], |row| row.get(0)).unwrap()
        };
        assert_eq!(recorded(&conn), None);
        let database = Mutex::new(conn);
        assert_eq!(run_if_needed(&database, &state, &root, &|| false), 0, "the earlier version already checked this folder");
        assert_eq!(recorded(&database.lock()).as_deref(), Some(VERSION));
        assert_eq!(run_if_needed(&database, &elsewhere, &root, &|| false), 0, "the catalog alone now says it was checked");
        let unchanged: i64 =
            database.lock().query_row("SELECT COUNT(*) FROM files WHERE created_at = 1700000000", [], |row| row.get(0)).unwrap();
        assert_eq!(unchanged, 1);
        std::fs::remove_dir_all(scratch).unwrap();
    }

    #[test]
    fn a_catalog_moved_without_its_state_folder_is_not_checked_again() {
        let scratch = std::env::temp_dir().join(format!("fileid-capture-dates-{}", crate::util::uuid::Uuid::new_v4()));
        let (root, state, elsewhere) = (scratch.join("Library"), scratch.join("state"), scratch.join("elsewhere"));
        std::fs::create_dir_all(&root).unwrap();
        let path = root.join("1.jpg");
        std::fs::write(&path, jpeg_taken_at("2019:07:04 12:00:00", "+00:00", "")).unwrap();
        let conn = crate::db::test_support::memory_db();
        conn.execute(
            "INSERT INTO files(id,path_text,path_hash,size_bytes,scanned_at,kind,extension,created_at) VALUES(1,?1,1,1,0,'image','jpg',1700000000)",
            params![path.to_str().unwrap()],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO library_roots(path,display,kind,added_at) VALUES(?1,?1,'internal',0)",
            params![root.to_string_lossy()],
        )
        .unwrap();
        let database = Mutex::new(conn);
        assert_eq!(run_if_needed(&database, &state, &root, &|| false), 1);
        database.lock().execute("UPDATE files SET created_at = 1700000000", []).unwrap();
        assert_eq!(run_if_needed(&database, &elsewhere, &root, &|| false), 0, "the catalog says this folder was checked");
        std::fs::remove_dir_all(scratch).unwrap();
    }

    #[test]
    fn a_cancelled_pass_keeps_its_fixes_and_the_next_pass_resumes_after_them() {
        let scratch = std::env::temp_dir().join(format!("fileid-capture-resume-{}", crate::util::uuid::Uuid::new_v4()));
        let (root, state) = (scratch.join("Library"), scratch.join("state"));
        std::fs::create_dir_all(&root).unwrap();
        let conn = crate::db::test_support::memory_db();
        for id in 1..=3_i64 {
            let path = root.join(format!("{id}.jpg"));
            std::fs::write(&path, jpeg_taken_at("2019:07:04 12:00:00", "+00:00", "")).unwrap();
            conn.execute(
                "INSERT INTO files(id,path_text,path_hash,size_bytes,scanned_at,kind,extension,created_at) VALUES(?1,?2,?1,1,0,'image','jpg',1700000000)",
                params![id, path.to_str().unwrap()],
            )
            .unwrap();
        }
        let database = Mutex::new(conn);
        let stop = std::sync::atomic::AtomicBool::new(false);
        let cancelled = || stop.load(std::sync::atomic::Ordering::SeqCst);
        let after_first_photo = |step: super::super::catch_up::Progress| {
            if matches!(step, super::super::catch_up::Progress::Advance(_)) {
                stop.store(true, std::sync::atomic::Ordering::SeqCst);
            }
        };
        assert_eq!(run_chunked(&database, &state, &root, &cancelled, &after_first_photo, 1), 1);
        assert!(progress_path(&state, &root).exists());
        assert!(!marker(&state, &root).exists());
        let fixed: i64 = database.lock().query_row("SELECT COUNT(*) FROM files WHERE created_at < 1600000000", [], |row| row.get(0)).unwrap();
        assert_eq!(fixed, 1, "the photo checked before the cancel keeps its corrected date");
        std::fs::remove_file(root.join("1.jpg")).unwrap();
        assert_eq!(run_if_needed(&database, &state, &root, &|| false), 2, "the resumed pass starts after the checked photo");
        assert!(marker(&state, &root).exists());
        std::fs::remove_dir_all(scratch).unwrap();
    }
}
