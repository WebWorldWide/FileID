// Shared by new_sqlite.rs and old_sqlite.rs: each defines `sql` (the binding under test), so both sides run identical
// cases against the engine's pragmas and `files` schema. Every case runs 7 times; the median is recorded.

use bench_util::{load_average, peak_rss_bytes, quantile, record};
use std::hint::black_box;
use std::path::{Path, PathBuf};
use std::time::Instant;

use crate::sql::{self, Connection, OptionalExtension, params};

const ROWS: usize = 100_000;
const RUNS: usize = 7;

const PRAGMAS: &[&str] = &[
    "PRAGMA journal_mode = WAL",
    "PRAGMA synchronous = NORMAL",
    "PRAGMA temp_store = MEMORY",
    "PRAGMA mmap_size = 268435456",
    "PRAGMA cache_size = -65536",
    "PRAGMA wal_autocheckpoint = 10000",
    "PRAGMA cache_spill = 0",
    "PRAGMA foreign_keys = ON",
];

const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS files (
    id            INTEGER PRIMARY KEY AUTOINCREMENT,
    path_text     TEXT    NOT NULL UNIQUE ON CONFLICT REPLACE,
    path_hash     INTEGER NOT NULL,
    bookmark      BLOB,
    size_bytes    INTEGER NOT NULL,
    created_at    DOUBLE,
    modified_at   DOUBLE,
    scanned_at    DOUBLE  NOT NULL,
    kind          TEXT    NOT NULL,
    extension     TEXT    NOT NULL,
    phash         INTEGER,
    aesthetic     DOUBLE,
    has_faces     INTEGER NOT NULL DEFAULT 0,
    has_text      INTEGER NOT NULL DEFAULT 0,
    camera_model  TEXT,
    location_lat  DOUBLE,
    location_lon  DOUBLE,
    failed        INTEGER NOT NULL DEFAULT 0,
    error_message TEXT
);
CREATE INDEX IF NOT EXISTS index_files_on_path_hash ON files(path_hash);
CREATE INDEX IF NOT EXISTS index_files_on_kind      ON files(kind);
CREATE INDEX IF NOT EXISTS idx_files_phash          ON files(phash) WHERE phash IS NOT NULL;
CREATE INDEX IF NOT EXISTS idx_files_scanned        ON files(scanned_at);
CREATE TABLE IF NOT EXISTS tags (
    file_id INTEGER NOT NULL REFERENCES files(id) ON DELETE CASCADE,
    tag     TEXT    NOT NULL,
    source  TEXT    NOT NULL,
    PRIMARY KEY (file_id, tag)
);
";

const INSERT: &str = "INSERT INTO files (path_text, path_hash, bookmark, size_bytes, created_at, modified_at, scanned_at, \
     kind, extension, phash, aesthetic, has_faces, has_text, camera_model) \
     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14)";
const KINDS: [&str; 5] = ["image", "video", "document", "audio", "other"];

fn open(path: &Path) -> Connection {
    let conn = Connection::open(path).unwrap();
    for pragma in PRAGMAS {
        conn.execute_batch(pragma).unwrap();
    }
    conn.set_prepared_statement_cache_capacity(32);
    conn
}

fn fresh(dir: &Path, name: &str) -> (PathBuf, Connection) {
    let path = dir.join(name);
    for ext in ["", "-wal", "-shm"] {
        let _ = std::fs::remove_file(format!("{}{ext}", path.display()));
    }
    let conn = open(&path);
    conn.execute_batch(SCHEMA).unwrap();
    (path, conn)
}

fn insert_rows(conn: &mut Connection, start: usize, count: usize, rng: &mut bench_util::Rng) {
    for chunk in (start..start + count).collect::<Vec<_>>().chunks(500) {
        let tx = conn.transaction().unwrap();
        {
            let mut stmt = tx.prepare_cached(INSERT).unwrap();
            for &i in chunk {
                let kind = KINDS[i % KINDS.len()];
                let path = format!("/Volumes/Library/Photos/{}/{:04}/IMG_{i:06}.{kind}", 2000 + i % 26, i / 1000);
                let bookmark = (i % 3 == 0).then(|| vec![(i % 251) as u8; 48]);
                stmt.execute(params![
                    path,
                    (rng.next_u64() >> 1) as i64,
                    bookmark,
                    (rng.next_u64() % 40_000_000) as i64,
                    1.6e9 + (i as f64) * 13.0,
                    1.6e9 + (i as f64) * 17.0,
                    1.7e9 + i as f64,
                    kind,
                    "jpg",
                    (i % 7 != 0).then(|| (rng.next_u64() >> 1) as i64 % 20_000),
                    (i % 2 == 0).then(|| (rng.next_u64() % 1000) as f64 / 1000.0),
                    (i % 5 == 0) as i64,
                    (i % 11 == 0) as i64,
                    (i % 4 == 0).then_some("Canon EOS R6"),
                ])
                .unwrap();
            }
        }
        tx.commit().unwrap();
    }
}

fn median(mut samples: Vec<f64>) -> f64 {
    samples.sort_by(f64::total_cmp);
    quantile(&samples, 0.5)
}

fn per_op_ns(ops: usize, mut work: impl FnMut() -> usize) -> f64 {
    median(
        (0..RUNS)
            .map(|_| {
                let start = Instant::now();
                black_box(work());
                start.elapsed().as_secs_f64() * 1e9 / ops as f64
            })
            .collect(),
    )
}

#[derive(Debug)]
struct ListRow {
    id: i64,
    path: String,
    size: i64,
    modified: Option<f64>,
    kind: String,
    aesthetic: Option<f64>,
}

fn list_row(row: &sql::Row<'_>) -> sql::Result<ListRow> {
    Ok(ListRow {
        id: row.get(0)?,
        path: row.get(1)?,
        size: row.get(2)?,
        modified: row.get(3)?,
        kind: row.get(4)?,
        aesthetic: row.get(5)?,
    })
}

pub fn main(impl_name: &str) {
    let dir = PathBuf::from(std::env::args().nth(1).expect("usage: <bin> <scratch dir> [open]"));
    std::fs::create_dir_all(&dir).unwrap();
    let load = load_average();
    if std::env::args().nth(2).as_deref() == Some("open") {
        return open_only(impl_name, &dir, load);
    }
    if std::env::args().nth(2).as_deref() == Some("oneshot") {
        return one_shot(impl_name, &dir, load);
    }
    if std::env::args().nth(2).as_deref() == Some("rows") {
        return row_reads(impl_name, &dir, load);
    }
    let mut rng = bench_util::Rng(11);

    // Bulk insert through the dbwriter's pattern: cached INSERT, 500-row transactions.
    let mut rates = Vec::new();
    for _ in 0..RUNS {
        let (_, mut conn) = fresh(&dir, "insert.sqlite");
        let start = Instant::now();
        insert_rows(&mut conn, 0, ROWS, &mut rng);
        rates.push(ROWS as f64 / start.elapsed().as_secs_f64());
    }
    record!("impl" => impl_name, "case" => "bulk_insert_cached", "rows_per_s" => median(rates), "rows" => ROWS, "load" => load);

    // The same rows through `Connection::execute`, as most engine writes are made.
    let mut rates = Vec::new();
    let n = ROWS / 5;
    for _ in 0..RUNS {
        let (_, conn) = fresh(&dir, "execute.sqlite");
        let start = Instant::now();
        let tx = conn.unchecked_transaction().unwrap();
        for i in 0..n {
            tx.execute(
                "INSERT INTO files (path_text, path_hash, size_bytes, scanned_at, kind, extension) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                params![format!("/p/{i}"), i as i64, i as i64 * 3, 1.7e9, "image", "jpg"],
            )
            .unwrap();
            tx.execute("INSERT INTO tags (file_id, tag, source) VALUES (?1, ?2, 'clip')", params![i as i64 + 1, "beach"])
                .unwrap();
        }
        tx.commit().unwrap();
        rates.push((2 * n) as f64 / start.elapsed().as_secs_f64());
    }
    record!("impl" => impl_name, "case" => "insert_execute", "rows_per_s" => median(rates), "rows" => 2 * n, "load" => load);

    let (path, mut conn) = fresh(&dir, "query.sqlite");
    insert_rows(&mut conn, 0, ROWS, &mut rng);
    conn.execute_batch("ANALYZE").unwrap();
    let ids: Vec<i64> = (0..ROWS).map(|_| 1 + (rng.next_u64() % ROWS as u64) as i64).collect();

    let point = per_op_ns(ids.len(), || {
        ids.iter()
            .map(|id| {
                conn.query_row("SELECT path_text, size_bytes, modified_at, kind FROM files WHERE id = ?1", [id], |r| {
                    Ok(r.get::<_, String>(0)?.len() as i64 + r.get::<_, i64>(1)?)
                })
                .unwrap() as usize
            })
            .fold(0, usize::wrapping_add)
    });
    record!("impl" => impl_name, "case" => "point_query_row", "ns_per_op" => point, "ops" => ids.len(), "load" => load);

    let point_cached = per_op_ns(ids.len(), || {
        ids.iter()
            .map(|id| {
                let mut stmt =
                    conn.prepare_cached("SELECT path_text, size_bytes, modified_at, kind FROM files WHERE id = ?1").unwrap();
                stmt.query_row([id], |r| Ok(r.get::<_, String>(0)?.len() as i64 + r.get::<_, i64>(1)?)).unwrap() as usize
            })
            .fold(0, usize::wrapping_add)
    });
    record!("impl" => impl_name, "case" => "point_prepare_cached", "ns_per_op" => point_cached, "ops" => ids.len(), "load" => load);

    let lookups = &ids[..20_000];
    let path_lookup = per_op_ns(lookups.len(), || {
        lookups
            .iter()
            .map(|id| {
                let path = format!(
                    "/Volumes/Library/Photos/{}/{:04}/IMG_{:06}.{}",
                    2000 + (*id as usize - 1) % 26,
                    (*id as usize - 1) / 1000,
                    *id - 1,
                    KINDS[(*id as usize - 1) % KINDS.len()]
                );
                conn.query_row("SELECT id FROM files WHERE path_text = ?1", [&path], |r| r.get::<_, i64>(0))
                    .optional()
                    .unwrap()
                    .unwrap_or(0) as usize
            })
            .fold(0, usize::wrapping_add)
    });
    record!("impl" => impl_name, "case" => "path_lookup_optional", "ns_per_op" => path_lookup, "ops" => lookups.len(), "load" => load);

    let updates = &ids[..20_000];
    let update = per_op_ns(updates.len(), || {
        let tx = conn.unchecked_transaction().unwrap();
        for (n, id) in updates.iter().enumerate() {
            tx.execute("UPDATE files SET aesthetic = ?1, has_text = ?2 WHERE id = ?3", params![n as f64 / 1e5, n % 2, id])
                .unwrap();
        }
        tx.commit().unwrap();
        updates.len()
    });
    record!("impl" => impl_name, "case" => "update_execute", "ns_per_op" => update, "ops" => updates.len(), "load" => load);

    // Library listing pages: a filtered, sorted page of 500 rows, as the GTK and TUI library views ask for.
    let pages = 40;
    let listing = per_op_ns(pages, || {
        let mut total = 0;
        for page in 0..pages {
            let mut stmt = conn
                .prepare(
                    "SELECT id, path_text, size_bytes, modified_at, kind, aesthetic FROM files f \
                     WHERE f.failed = 0 AND (:kind IS NULL OR f.kind = :kind) AND (:like IS NULL OR f.path_text LIKE :like ESCAPE '\\') \
                     ORDER BY f.scanned_at DESC, f.id DESC LIMIT :limit OFFSET :offset",
                )
                .unwrap();
            let kind = (page % 2 == 0).then_some("image");
            let like = (page % 3 == 0).then_some("%/2011/%");
            let rows = stmt
                .query_map(
                    sql::named_params! {":kind": kind, ":like": like, ":limit": 500, ":offset": page * 250},
                    list_row,
                )
                .unwrap()
                .collect::<sql::Result<Vec<_>>>()
                .unwrap();
            total += rows.iter().map(|r| r.path.len() + r.kind.len() + r.id as usize).sum::<usize>();
            total += rows.iter().filter(|r| r.modified.is_some() && r.aesthetic.is_some() && r.size >= 0).count();
        }
        total
    });
    record!("impl" => impl_name, "case" => "library_page_500", "ns_per_op" => listing, "ops" => pages, "load" => load);

    // Duplicate grouping: candidate groups by phash, then their members through 500-id IN lists.
    let dupes = per_op_ns(1, || {
        let mut stmt = conn
            .prepare(
                "SELECT phash, group_concat(id) FROM files WHERE failed = 0 AND phash IS NOT NULL \
                 GROUP BY phash HAVING count(*) > 1 ORDER BY sum(size_bytes) DESC",
            )
            .unwrap();
        let groups: Vec<(i64, String)> =
            stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?))).unwrap().collect::<sql::Result<_>>().unwrap();
        let member_ids: Vec<i64> =
            groups.iter().flat_map(|(_, ids)| ids.split(',').map(|id| id.parse::<i64>().unwrap())).collect();
        let mut total = 0;
        for chunk in member_ids.chunks(500) {
            let q = format!(
                "SELECT id, path_text, size_bytes, modified_at, kind, aesthetic FROM files WHERE failed = 0 AND id IN ({})",
                vec!["?"; chunk.len()].join(",")
            );
            let mut stmt = conn.prepare(&q).unwrap();
            total += stmt.query_map(sql::params_from_iter(chunk), list_row).unwrap().map(|r| r.unwrap().size as usize).sum::<usize>();
        }
        total + groups.len()
    });
    record!("impl" => impl_name, "case" => "duplicate_groups", "ns_per_op" => dupes, "ops" => 1, "load" => load);

    // Restructure planning reads every active file with its tags.
    let plan = per_op_ns(ROWS, || {
        let mut stmt = conn
            .prepare_cached(
                "SELECT f.id, f.path_text, f.size_bytes, f.modified_at, f.kind, f.aesthetic, f.created_at, f.camera_model, \
                 f.has_faces, f.extension FROM files f WHERE f.failed = 0 ORDER BY f.path_text",
            )
            .unwrap();
        let mut rows = stmt.query([]).unwrap();
        let mut total = 0usize;
        while let Some(row) = rows.next().unwrap() {
            let path: String = row.get(1).unwrap();
            let camera: Option<String> = row.get(7).unwrap();
            let created: Option<f64> = row.get(6).unwrap();
            let faces: bool = row.get(8).unwrap();
            total += path.len() + camera.map_or(0, |c| c.len()) + created.is_some() as usize + faces as usize;
            total += row.get::<_, i64>(0).unwrap() as usize;
        }
        total
    });
    record!("impl" => impl_name, "case" => "restructure_scan", "ns_per_row" => plan, "rows" => ROWS, "load" => load);
    drop(conn);

    // Startup: open an existing library, apply the pragmas and read the schema version.
    let opens = 200;
    let startup = per_op_ns(opens, || {
        (0..opens)
            .map(|_| {
                let conn = open(&path);
                conn.query_row("PRAGMA user_version", [], |r| r.get::<_, i64>(0)).unwrap() as usize
                    + conn.query_row("SELECT count(*) FROM sqlite_master", [], |r| r.get::<_, i64>(0)).unwrap() as usize
            })
            .sum()
    });
    record!("impl" => impl_name, "case" => "open_existing", "ns_per_op" => startup, "ops" => opens, "load" => load);
    record!("impl" => impl_name, "case" => "peak_rss", "bytes" => peak_rss_bytes(), "load_end" => load_average());
}

/// Startup alone, with enough opens to resolve differences of a few microseconds.
fn open_only(impl_name: &str, dir: &Path, load: f64) {
    let (path, mut conn) = fresh(dir, "open.sqlite");
    insert_rows(&mut conn, 0, 1000, &mut bench_util::Rng(3));
    drop(conn);
    let opens = 2000;
    let bare = per_op_ns(opens, || (0..opens).map(|_| open(&path).is_autocommit() as usize).sum());
    record!("impl" => impl_name, "case" => "open_pragmas_close", "ns_per_op" => bare, "ops" => opens, "load" => load);
    let queried = per_op_ns(opens, || {
        (0..opens)
            .map(|_| {
                let conn = open(&path);
                conn.query_row("PRAGMA user_version", [], |r| r.get::<_, i64>(0)).unwrap() as usize
                    + conn.query_row("SELECT count(*) FROM sqlite_master", [], |r| r.get::<_, i64>(0)).unwrap() as usize
            })
            .sum()
    });
    record!("impl" => impl_name, "case" => "open_query_close", "ns_per_op" => queried, "ops" => opens, "load" => load);
}

/// Statements run once each (migration checks, generated SQL): the cost of preparing through `execute` and
/// `query_row` when nothing is reused.
/// Separates per-row binding cost (an unsorted scan read through `query_map`) from work done entirely inside
/// SQLite (a sort that returns one row).
fn row_reads(impl_name: &str, dir: &Path, load: f64) {
    let (_, mut conn) = fresh(dir, "rows.sqlite");
    insert_rows(&mut conn, 0, ROWS, &mut bench_util::Rng(7));
    let mut samples = Vec::new();
    for _ in 0..RUNS {
        let start = Instant::now();
        let mut stmt = conn.prepare("SELECT id, path_text, size_bytes, modified_at, kind, aesthetic FROM files").unwrap();
        let n = stmt.query_map([], list_row).unwrap().fold(0, |n, r| n + usize::from(!r.unwrap().path.is_empty()));
        assert_eq!(n, ROWS);
        samples.push(start.elapsed().as_nanos() as f64 / ROWS as f64);
    }
    record!("impl" => impl_name, "case" => "scan_rows_unsorted", "ns_per_row" => median(samples), "rows" => ROWS, "load" => load);
    let mut samples = Vec::new();
    for _ in 0..RUNS {
        let start = Instant::now();
        let n: i64 = conn
            .query_row("SELECT count(*) FROM (SELECT path_text FROM files ORDER BY path_text DESC)", [], |r| r.get(0))
            .unwrap();
        assert_eq!(n as usize, ROWS);
        samples.push(start.elapsed().as_nanos() as f64 / ROWS as f64);
    }
    record!("impl" => impl_name, "case" => "sort_inside_sqlite", "ns_per_row" => median(samples), "rows" => ROWS, "load" => load);
}

fn one_shot(impl_name: &str, dir: &Path, load: f64) {
    let (_, mut conn) = fresh(dir, "oneshot.sqlite");
    insert_rows(&mut conn, 0, 1000, &mut bench_util::Rng(5));
    let n = 20_000;
    let mut round = 0;
    let q = per_op_ns(n, || {
        round += 1;
        (0..n)
            .map(|i| {
                let sql = format!("SELECT count(*) + {i} + {round} FROM files WHERE kind = ?1");
                conn.query_row(&sql, ["image"], |r| r.get::<_, i64>(0)).unwrap() as usize
            })
            .sum()
    });
    record!("impl" => impl_name, "case" => "one_shot_query_row", "ns_per_op" => q, "ops" => n, "load" => load);
    let e = per_op_ns(n, || {
        round += 1;
        let tx = conn.unchecked_transaction().unwrap();
        for i in 0..n {
            let sql = format!("UPDATE files SET aesthetic = {i}.{round} WHERE id = ?1");
            tx.execute(&sql, [1 + (i % 1000) as i64]).unwrap();
        }
        tx.commit().unwrap();
        n
    });
    record!("impl" => impl_name, "case" => "one_shot_execute", "ns_per_op" => e, "ops" => n, "load" => load);
    let p = per_op_ns(n, || {
        round += 1;
        (0..n)
            .map(|i| {
                let sql = format!("SELECT count(*) + {i} + {round} FROM files WHERE kind = ?1");
                conn.prepare(&sql).unwrap().parameter_count()
            })
            .sum()
    });
    record!("impl" => impl_name, "case" => "one_shot_prepare", "ns_per_op" => p, "ops" => n, "load" => load);
}
