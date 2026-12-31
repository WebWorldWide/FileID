//! Export only the searchable projection of the catalog. No migrations or source writes.
use crate::context::{Ctx, print_json};
use fileid_engine::util::error::{Result, bail};
use fileid_sqlite::{Connection, params};
use fileid_store::{Database, Query, Record};
use std::{collections::BTreeMap, path::Path, time::Instant};

fn read_catalog(conn: &Connection) -> Result<Vec<Record>> {
    let mut files = conn.prepare(
        "SELECT id, path_text, kind, extension, size_bytes, failed FROM files ORDER BY id",
    )?;
    let mut cursor = files.query([])?;
    let mut rows = Vec::new();
    while let Some(r) = cursor.next()? {
        let bytes: i64 = r.get(4)?;
        let failed: i64 = r.get(5)?;
        if bytes < 0 || !(0..=1).contains(&failed) {
            bail!("invalid file size or failure flag");
        }
        rows.push(Record {
            id: r.get(0)?,
            path: r.get(1)?,
            kind: r.get(2)?,
            extension: r.get(3)?,
            bytes: bytes as u64,
            failed: failed == 1,
            tags: Vec::new(),
        });
    }
    let mut tags = conn.prepare(
        "SELECT DISTINCT file_id, tag COLLATE BINARY FROM tags \
         ORDER BY file_id, tag COLLATE BINARY",
    )?;
    let mut cursor = tags.query([])?;
    let mut i = 0;
    while let Some(r) = cursor.next()? {
        let id: i64 = r.get(0)?;
        while i < rows.len() && rows[i].id < id {
            i += 1;
        }
        if i == rows.len() || rows[i].id != id {
            bail!("orphan tag in catalog");
        }
        rows[i].tags.push(r.get(1)?);
    }
    Ok(rows)
}

#[derive(Default)]
struct Timing {
    queries: usize,
    sql_us: u64,
    store_us: u64,
}

fn compare(conn: &Connection, db: &Database) -> Result<Timing> {
    let mut freq = BTreeMap::new();
    for r in db.records() {
        for tag in &r.tags {
            *freq.entry(tag.as_str()).or_insert(0usize) += 1;
        }
    }
    let mut ranked: Vec<_> = freq.into_iter().collect();
    ranked.sort_by_key(|&(_, n)| std::cmp::Reverse(n));
    let mut terms: Vec<_> = ranked
        .iter()
        .take(32)
        .chain(
            ranked
                .iter()
                .skip(32)
                .step_by(ranked.len().saturating_sub(32).div_ceil(224).max(1)),
        )
        .map(|&(s, _)| s)
        .collect();
    terms.push("__fileid_absent_tag_probe__");
    let mut stmt = conn.prepare(
        "SELECT DISTINCT file_id FROM tags WHERE tag COLLATE BINARY=?1 ORDER BY file_id",
    )?;
    let mut sql = || -> Result<Vec<Vec<i64>>> {
        let mut all = Vec::with_capacity(terms.len());
        for t in &terms {
            let mut ids = Vec::new();
            let mut rows = stmt.query(params![*t])?;
            while let Some(row) = rows.next()? {
                ids.push(row.get(0)?);
            }
            all.push(ids);
        }
        Ok(all)
    };
    let native = || -> Vec<Vec<i64>> {
        terms
            .iter()
            .map(|&t| {
                db.search(&Query {
                    tags: vec![t],
                    ..Default::default()
                })
                .into_iter()
                .map(|r| r.id)
                .collect()
            })
            .collect()
    };
    let baseline = sql()?;
    if baseline != native() {
        bail!("tag result mismatch");
    }
    let mut a = [0; 7];
    let mut b = [0; 7];
    for i in 0..7 {
        for sql_first in [i % 2 == 0, i % 2 != 0] {
            let start = Instant::now();
            let results = if sql_first { sql()? } else { native() };
            let elapsed = start.elapsed().as_micros() as u64;
            if results != baseline {
                bail!("inconsistent tag results");
            }
            if sql_first {
                a[i] = elapsed;
            } else {
                b[i] = elapsed;
            }
        }
    }
    a.sort_unstable();
    b.sort_unstable();
    Ok(Timing {
        queries: terms.len(),
        sql_us: a[3],
        store_us: b[3],
    })
}

pub fn run(ctx: &Ctx, path: &Path, benchmark: bool) -> Result<()> {
    ctx.require_db_exists()?;
    if path.try_exists()? {
        bail!("destination already exists");
    }
    let conn = fileid_engine::db::open_read(&ctx.db)?;
    conn.execute_batch("BEGIN")?;
    let start = Instant::now();
    let rows = read_catalog(&conn)?;
    Database::create(path, rows)?;
    let export_ms = start.elapsed().as_millis() as u64;
    let start = Instant::now();
    let db = Database::open(path)?;
    let open_us = start.elapsed().as_micros() as u64;
    if db.records() != read_catalog(&conn)? {
        bail!("snapshot read-back mismatch");
    }
    let timing = if benchmark {
        compare(&conn, &db)?
    } else {
        Timing::default()
    };
    conn.execute_batch("COMMIT")?;
    let files = db.records().len();
    let tags: usize = db.records().iter().map(|r| r.tags.len()).sum();
    let bytes = path.metadata()?.len();
    if ctx.json {
        print_json(&fileid_json::json!({
            "command":"snapshot","files":files,"tags":tags,"bytes":bytes,"exportMs":export_ms,
            "openUs":open_us,"benchmarkQueries":timing.queries,"sqliteMedianUs":timing.sql_us,"fileidMedianUs":timing.store_us
        }));
    } else {
        println!(
            "Verified {files} files and {tags} unique file/tag pairs ({bytes} bytes). Export {export_ms} ms, reopen {open_us} us."
        );
        if benchmark {
            println!(
                "{} warm tag searches, median of 7 batches. SQLite {} us, FileID {} us.",
                timing.queries, timing.sql_us, timing.store_us
            );
        }
    }
    Ok(())
}

pub fn search(ctx: &Ctx, path: &Path, contains: &str, tags: &[String], limit: usize) -> Result<()> {
    let db = Database::open(path)?;
    let mut rows = db.search(&Query {
        contains: (!contains.is_empty()).then_some(contains),
        tags: tags.iter().map(String::as_str).collect(),
        ..Default::default()
    });
    let total = rows.len();
    rows.truncate(limit);
    if ctx.json {
        let results: Vec<_> = rows
            .iter()
            .map(|r| {
                fileid_json::json!({
                    "id":r.id,"path":r.path,"kind":r.kind,"sizeBytes":r.bytes,
                    "extension":r.extension,"failed":r.failed,"tags":r.tags
                })
            })
            .collect();
        print_json(&fileid_json::json!({
            "command":"search","generation":db.generation(),"count":results.len(),
            "total":total,"results":results
        }));
    } else {
        println!("Showing {} of {total} snapshot matches.", rows.len());
        for r in rows {
            println!("  {}  {}", r.id, crate::context::terminal_text(&r.path));
        }
    }
    Ok(())
}
