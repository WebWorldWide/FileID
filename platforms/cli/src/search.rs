//! `fileid search`: model-free FTS keyword search over the engine's `doc_fts` and `ocr_fts` indexes, plus a filename fallback. `--similar` ranks CLIP embeddings, which only a full engine scan writes.

use std::cmp::Reverse;
use std::collections::{BTreeMap, BinaryHeap};

use fileid_engine::util::error::{Result, bail};
use fileid_sqlite::params;

use crate::context::{Ctx, display_path, escape_like, file_size_i64, print_json, resolve_file_id};

struct Hit {
    id: i64,
    path: String,
    kind: String,
    size: i64,
    source: &'static str,
    snippet: Option<String>,
    /// Rank within this hit's source tier (0 = best), so relevance order survives the id-keyed dedup.
    ordinal: usize,
}

struct ScoredHit {
    score: f32,
    hit: Hit,
}

impl PartialEq for ScoredHit {
    fn eq(&self, other: &Self) -> bool {
        self.score.to_bits() == other.score.to_bits() && self.hit.id == other.hit.id
    }
}

impl Eq for ScoredHit {}

impl PartialOrd for ScoredHit {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for ScoredHit {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        self.score
            .total_cmp(&other.score)
            .then_with(|| self.hit.id.cmp(&other.hit.id))
    }
}

fn keep_top_k(heap: &mut BinaryHeap<Reverse<ScoredHit>>, candidate: ScoredHit, limit: usize) {
    if limit == 0 {
        return;
    }
    if heap.len() < limit {
        heap.push(Reverse(candidate));
    } else if heap.peek().is_some_and(|worst| candidate > worst.0) {
        let _ = heap.pop();
        heap.push(Reverse(candidate));
    }
}

pub fn run(ctx: &Ctx, terms: &[String], similar: Option<&str>, limit: usize) -> Result<()> {
    if let Some(seed) = similar {
        return run_similar(ctx, seed, limit);
    }
    let raw = terms.join(" ");
    let raw = raw.trim();
    if raw.is_empty() {
        bail!("empty search query");
    }
    ctx.require_db_exists()?;
    let conn = fileid_engine::db::open_read(&ctx.db)?;
    let fts_expr = fileid_engine::read::text::fts_phrase_query(raw);

    // Re-sort by source tier so content matches lead.
    let mut hits: BTreeMap<i64, Hit> = BTreeMap::new();

    if !fts_expr.is_empty() {
        collect_fts(&conn, "doc_fts", &fts_expr, limit, "content", &mut hits)?;
        collect_fts(&conn, "ocr_fts", &fts_expr, limit, "ocr", &mut hits)?;
    }
    collect_filename(&conn, raw, limit, &mut hits)?;

    let mut rows: Vec<Hit> = hits.into_values().collect();
    fileid_engine::util::sort::sort_by_key(&mut rows, |h| (source_rank(h.source), h.ordinal, h.id));
    rows.truncate(limit);

    if ctx.json {
        let arr: Vec<fileid_json::Value> = rows
            .iter()
            .map(|h| {
                fileid_json::json!({
                    "id": h.id,
                    "path": h.path,
                    "kind": h.kind,
                    "sizeBytes": h.size,
                    "matchedOn": h.source,
                    "snippet": h.snippet,
                })
            })
            .collect();
        print_json(&fileid_json::json!({
            "command": "search",
            "query": raw,
            "count": arr.len(),
            "results": arr,
        }));
        return Ok(());
    }

    if rows.is_empty() {
        println!("No matches for {}.", ctx.bold(raw));
        return Ok(());
    }
    println!("{} match(es) for {}:", rows.len(), ctx.bold(raw));
    for h in &rows {
        println!(
            "  {}  {}",
            ctx.bold(&display_path(&h.path)),
            ctx.dim(&format!(
                "[{}, {}, {}]",
                h.kind,
                file_size_i64(h.size),
                h.source
            ))
        );
        if let Some(s) = &h.snippet {
            let one_line: String = s.split_whitespace().collect::<Vec<_>>().join(" ");
            if !one_line.is_empty() {
                println!("      {}", ctx.dim(&one_line));
            }
        }
    }
    Ok(())
}

fn collect_fts(
    conn: &fileid_sqlite::Connection,
    table: &str,
    expr: &str,
    limit: usize,
    source: &'static str,
    out: &mut BTreeMap<i64, Hit>,
) -> Result<()> {
    let sql = format!(
        "SELECT f.id, f.path_text, f.kind, f.size_bytes, \
         snippet({table}, 0, '', '', '…', 10) \
         FROM {table} JOIN files f ON f.id = {table}.rowid \
         WHERE {table} MATCH ?1 AND f.failed = 0 ORDER BY rank LIMIT ?2"
    );
    let mut stmt = conn.prepare(&sql)?;
    let rows = stmt.query_map(params![expr, limit as i64], |r| {
        Ok(Hit {
            id: r.get(0)?,
            path: r.get(1)?,
            kind: r.get(2)?,
            size: r.get(3)?,
            source,
            snippet: r.get::<_, Option<String>>(4)?,
            ordinal: 0,
        })
    })?;
    for (i, row) in rows.enumerate() {
        let mut hit = row?;
        hit.ordinal = i;
        out.entry(hit.id).or_insert(hit);
    }
    Ok(())
}

fn has_files_search_fts(conn: &fileid_sqlite::Connection) -> bool {
    conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = 'files_search_fts')",
        [],
        |r| r.get::<_, i64>(0),
    )
    .unwrap_or(0)
        != 0
}

fn trigram_path_query(normalized_lower: &str) -> String {
    format!("path_search : \"{}\"", normalized_lower.replace('"', "\"\""))
}

fn collect_filename(
    conn: &fileid_sqlite::Connection,
    raw: &str,
    limit: usize,
    out: &mut BTreeMap<i64, Hit>,
) -> Result<()> {
    // Escape LIKE metacharacters so a literal `%` or `_` matches itself; lowercase first to match `lower(…)`. Both sides are
    // NFC (`path_search` is the path's NFC shadow), so "Café" finds a name stored decomposed and the other way round.
    let query = fileid_engine::pipeline::dbwriter::nfc_path_search(raw).to_lowercase();
    let like = format!("%{}%", escape_like(&query));
    // Trigram FTS requires at least 3 Unicode characters; shorter queries and older DBs without `files_search_fts` fall back to LIKE.
    let mut hits = Vec::new();
    if query.chars().count() >= 3 && has_files_search_fts(conn) {
        let trigram = trigram_path_query(&query);
        let mut stmt = conn.prepare(
            "SELECT f.id, f.path_text, f.kind, f.size_bytes \
             FROM files_search_fts \
             JOIN files f ON f.id = files_search_fts.rowid \
             WHERE files_search_fts MATCH ?1 \
               AND f.failed = 0 \
               AND lower(COALESCE(f.path_search, f.path_text)) LIKE ?2 ESCAPE '\\' \
             LIMIT ?3",
        )?;
        let rows = stmt.query_map(params![trigram, like, limit as i64], |r| {
            Ok(Hit {
                id: r.get(0)?,
                path: r.get(1)?,
                kind: r.get(2)?,
                size: r.get(3)?,
                source: "filename",
                snippet: None,
                ordinal: 0,
            })
        })?;
        for row in rows {
            hits.push(row?);
        }
    } else {
        let mut stmt = conn.prepare(
            "SELECT id, path_text, kind, size_bytes FROM files \
             WHERE failed = 0 AND lower(COALESCE(path_search, path_text)) LIKE ?1 ESCAPE '\\' LIMIT ?2",
        )?;
        let rows = stmt.query_map(params![like, limit as i64], |r| {
            Ok(Hit {
                id: r.get(0)?,
                path: r.get(1)?,
                kind: r.get(2)?,
                size: r.get(3)?,
                source: "filename",
                snippet: None,
                ordinal: 0,
            })
        })?;
        for row in rows {
            hits.push(row?);
        }
    }
    for (i, mut hit) in hits.into_iter().enumerate() {
        hit.ordinal = i;
        out.entry(hit.id).or_insert(hit);
    }
    Ok(())
}

fn source_rank(source: &str) -> u8 {
    match source {
        "content" => 0,
        "ocr" => 1,
        _ => 2,
    }
}

/// `--similar <path-or-id>`: rank embedded files by cosine similarity to the
/// seed file's CLIP image embedding.
fn run_similar(ctx: &Ctx, seed: &str, limit: usize) -> Result<()> {
    ctx.require_db_exists()?;
    let conn = fileid_engine::db::open_read(&ctx.db)?;

    let Some(seed_id) = resolve_file_id(&conn, seed) else {
        return absent(
            ctx,
            "not_found",
            &format!("no indexed file matches {seed}"),
            None,
        );
    };

    let seed_vec: Option<Vec<f32>> = conn
        .query_row(
            "SELECT embedding FROM clip_embeddings WHERE file_id = ?1",
            params![seed_id],
            |r| r.get::<_, Vec<u8>>(0),
        )
        .ok()
        .map(|b| decode_embedding(&b));

    let Some(seed_vec) = seed_vec.filter(|v| !v.is_empty()) else {
        // Distinguish "no embeddings at all" (model-free library) from "this
        // particular file wasn't embedded".
        let total: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM clip_embeddings e JOIN files f ON f.id = e.file_id \
                 WHERE f.failed = 0",
                [],
                |r| r.get(0),
            )
            .unwrap_or(0);
        let (kind, msg) = if total == 0 {
            (
                "no_embeddings",
                "no CLIP embeddings in this library — run `fileid scan --models` (or a desktop \
                 scan) to populate them, then retry"
                    .to_string(),
            )
        } else {
            (
                "seed_not_embedded",
                format!(
                    "file #{seed_id} has no CLIP embedding (it may be a non-image, or predate the model scan)"
                ),
            )
        };
        return absent(ctx, kind, &msg, Some(seed_id));
    };
    let seed_norm = norm(&seed_vec);
    if seed_norm == 0.0 {
        return absent(
            ctx,
            "seed_not_embedded",
            "the seed embedding is degenerate (zero vector)",
            Some(seed_id),
        );
    }

    let mut stmt = conn.prepare(
        "SELECT f.id, f.path_text, f.kind, f.size_bytes, e.embedding \
         FROM clip_embeddings e JOIN files f ON f.id = e.file_id \
         WHERE e.file_id <> ?1 AND f.failed = 0",
    )?;
    let rows = stmt.query_map(params![seed_id], |r| {
        Ok((
            r.get::<_, i64>(0)?,
            r.get::<_, String>(1)?,
            r.get::<_, String>(2)?,
            r.get::<_, i64>(3)?,
            r.get::<_, Vec<u8>>(4)?,
        ))
    })?;
    let mut top = BinaryHeap::with_capacity(limit.saturating_add(1));
    for row in rows {
        let (id, path, kind, size, blob) = row?;
        let v = decode_embedding(&blob);
        let n = norm(&v);
        if v.len() != seed_vec.len() || n == 0.0 {
            continue;
        }
        let score = dot(&seed_vec, &v) / (seed_norm * n);
        if !score.is_finite() {
            continue;
        }
        keep_top_k(
            &mut top,
            ScoredHit {
                score,
                hit: Hit {
                    id,
                    path,
                    kind,
                    size,
                    source: "similar",
                    snippet: None,
                    ordinal: 0,
                },
            },
            limit,
        );
    }
    let mut scored: Vec<(f32, Hit)> = top.into_iter().map(|Reverse(v)| (v.score, v.hit)).collect();

    fileid_engine::util::sort::sort_by(&mut scored, |a, b| {
        b.0.total_cmp(&a.0).then_with(|| a.1.id.cmp(&b.1.id))
    });

    if ctx.json {
        let arr: Vec<fileid_json::Value> = scored
            .iter()
            .map(|(cos, h)| {
                fileid_json::json!({
                    "id": h.id,
                    "path": h.path,
                    "kind": h.kind,
                    "sizeBytes": h.size,
                    "similarity": cos,
                })
            })
            .collect();
        print_json(&fileid_json::json!({
            "command": "search",
            "mode": "similar",
            "seedId": seed_id,
            "count": arr.len(),
            "results": arr,
        }));
        return Ok(());
    }

    if scored.is_empty() {
        println!("No other embedded files to compare against.");
        return Ok(());
    }
    println!(
        "{} file(s) most similar to {}:",
        scored.len(),
        ctx.bold(seed)
    );
    for (cos, h) in &scored {
        println!(
            "  {}  {}",
            ctx.bold(&display_path(&h.path)),
            ctx.dim(&format!(
                "[{}, {}, cos {:.3}]",
                h.kind,
                file_size_i64(h.size),
                cos
            ))
        );
    }
    Ok(())
}

/// CLIP embeddings are stored as little-endian f32 BLOBs (mirror of the
/// engine's `floats_to_le_bytes`).
fn decode_embedding(bytes: &[u8]) -> Vec<f32> {
    bytes
        .as_chunks::<4>()
        .0
        .iter()
        .map(|c| f32::from_le_bytes([c[0], c[1], c[2], c[3]]))
        .collect()
}

fn dot(a: &[f32], b: &[f32]) -> f32 {
    a.iter().zip(b).map(|(x, y)| x * y).sum()
}

fn norm(v: &[f32]) -> f32 {
    v.iter().map(|x| x * x).sum::<f32>().sqrt()
}

fn absent(ctx: &Ctx, kind: &str, msg: &str, seed_id: Option<i64>) -> Result<()> {
    if ctx.json {
        print_json(&fileid_json::json!({
            "command": "search",
            "mode": "similar",
            "error": kind,
            "message": msg,
            "seedId": seed_id,
        }));
    }
    bail!("similarity search unavailable: {msg}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_search_tables_are_reported_as_errors() {
        let connection = fileid_sqlite::Connection::open_in_memory().unwrap();
        let mut hits = BTreeMap::new();
        assert!(collect_filename(&connection, "x", 10, &mut hits).is_err());
        assert!(collect_fts(&connection, "doc_fts", "x", 10, "content", &mut hits).is_err());
    }

    #[test]
    fn filename_search_treats_underscore_as_literal() {
        let conn = fileid_sqlite::Connection::open_in_memory().unwrap();
        conn.execute_batch(
            "CREATE TABLE files (id INTEGER PRIMARY KEY, path_text TEXT NOT NULL, \
             kind TEXT NOT NULL DEFAULT 'other', size_bytes INTEGER NOT NULL DEFAULT 0, \
             failed INTEGER NOT NULL DEFAULT 0, path_search TEXT);\
             INSERT INTO files (id, path_text) VALUES (1, '/seed/reportX2023.pdf');",
        )
        .unwrap();
        // `_` must not act as a single-char wildcard: the look-alike must miss.
        let mut hits = BTreeMap::new();
        collect_filename(&conn, "report_2023", 10, &mut hits).unwrap();
        assert!(hits.is_empty());

        // The literal underscore name matches once it is actually present.
        conn.execute(
            "INSERT INTO files (id, path_text) VALUES (2, '/seed/report_2023.pdf')",
            [],
        )
        .unwrap();
        let mut hits = BTreeMap::new();
        collect_filename(&conn, "report_2023", 10, &mut hits).unwrap();
        assert_eq!(hits.len(), 1);
        assert!(hits.contains_key(&2));
    }

    #[test]
    fn filename_search_matches_composed_and_decomposed_names() {
        let conn = fileid_sqlite::Connection::open_in_memory().unwrap();
        conn.execute_batch(
            "CREATE TABLE files (id INTEGER PRIMARY KEY, path_text TEXT NOT NULL, \
             kind TEXT NOT NULL DEFAULT 'other', size_bytes INTEGER NOT NULL DEFAULT 0, \
             failed INTEGER NOT NULL DEFAULT 0, path_search TEXT);",
        )
        .unwrap();
        for (id, name) in [
            (1, "/seed/Cafe\u{301} decomposed.jpg"),
            (2, "/seed/Caf\u{e9} composed.jpg"),
        ] {
            let search = fileid_engine::pipeline::dbwriter::nfc_path_search(name).into_owned();
            conn.execute(
                "INSERT INTO files (id, path_text, path_search) VALUES (?1, ?2, ?3)",
                params![id, name, search],
            )
            .unwrap();
        }
        for query in ["caf\u{e9}", "CAFE\u{301}"] {
            let mut hits = BTreeMap::new();
            collect_filename(&conn, query, 10, &mut hits).unwrap();
            assert_eq!(
                hits.keys().copied().collect::<Vec<_>>(),
                [1, 2],
                "{query:?}"
            );
        }
        let mut hits = BTreeMap::new();
        collect_filename(&conn, "cafe ", 10, &mut hits).unwrap();
        assert!(hits.is_empty(), "an accented name is not a plain-e match");
    }

    #[test]
    fn top_k_similarity_memory_is_bounded_and_ordered() {
        let mut heap = BinaryHeap::new();
        for id in 0..100_000 {
            keep_top_k(
                &mut heap,
                ScoredHit {
                    score: id as f32,
                    hit: Hit {
                        id,
                        path: String::new(),
                        kind: String::new(),
                        size: 0,
                        source: "similar",
                        snippet: None,
                        ordinal: 0,
                    },
                },
                25,
            );
            assert!(heap.len() <= 25);
        }
        let mut scores: Vec<f32> = heap.into_iter().map(|Reverse(v)| v.score).collect();
        scores.sort_by(|a, b| b.total_cmp(a));
        assert_eq!(scores.first().copied(), Some(99_999.0));
        assert_eq!(scores.last().copied(), Some(99_975.0));
    }

    #[test]
    fn filename_search_trigram_matches_like_across_query_shapes() {
        let conn = fileid_sqlite::Connection::open_in_memory().unwrap();
        fileid_engine::db::migrations::apply(&conn).unwrap();
        let corpus = [
            (1, "/seed/SunsetBeach.jpg", Some("unrelated")),
            (2, "/seed/other.jpg", Some("beach sunset description only")),
            (3, "/seed/report_2023.pdf", None),
            (4, "/seed/reportX2023.pdf", None),
            (5, "/seed/50%off_sale.png", None),
            (6, "/seed/say \"hi\" there.txt", None),
            (7, "/seed/Cafe\u{301} decomposed.jpg", None),
            (8, "/seed/Caf\u{e9} composed.jpg", None),
            (9, "/seed/東京タワー.jpg", None),
            (10, "/seed/ab.txt", None),
        ];
        for (id, path, desc) in corpus {
            let search = fileid_engine::pipeline::dbwriter::nfc_path_search(path).into_owned();
            conn.execute(
                "INSERT INTO files (id, path_text, path_search, path_hash, size_bytes, scanned_at, kind, extension, vlm_description) \
                 VALUES (?1, ?2, ?3, ?1, 10, 0, 'other', '', ?4)",
                params![id, path, search, desc],
            )
            .unwrap();
        }
        assert!(has_files_search_fts(&conn));

        let like_ids = |raw: &str| -> Vec<i64> {
            let q = fileid_engine::pipeline::dbwriter::nfc_path_search(raw).to_lowercase();
            let like = format!("%{}%", escape_like(&q));
            let mut stmt = conn
                .prepare(
                    "SELECT id FROM files \
                     WHERE failed = 0 AND lower(COALESCE(path_search, path_text)) LIKE ?1 ESCAPE '\\' \
                     ORDER BY id",
                )
                .unwrap();
            stmt.query_map(params![like], |r| r.get(0))
                .unwrap()
                .map(Result::unwrap)
                .collect()
        };

        for query in [
            "a",               // < 3 chars
            "ab",              // < 3 chars
            "東京",            // 2 Unicode chars (6 UTF-8 bytes) -> must use LIKE fallback
            "東京タ",          // 3 Unicode chars -> uses trigram index
            "beach",           // >= 3 chars, case-insensitive, must NOT match vlm_description-only row 2
            "SUNSET",          // uppercase
            "report_2023",     // underscore literal
            "50%off",          // percent literal
            "say \"hi\"",      // embedded double quotes
            "caf\u{e9}",       // NFC accented
            "CAFE\u{301}",     // NFD accented uppercase
        ] {
            let mut hits = BTreeMap::new();
            collect_filename(&conn, query, 50, &mut hits).unwrap();
            let got: Vec<i64> = hits.keys().copied().collect();
            let expected = like_ids(query);
            assert_eq!(got, expected, "mismatch for query {query:?}");
        }

        // Verify the >= 3-char query plan actually uses `files_search_fts` (no full `SCAN files`).
        let plan: Vec<String> = conn
            .prepare(
                "EXPLAIN QUERY PLAN \
                 SELECT f.id, f.path_text, f.kind, f.size_bytes \
                 FROM files_search_fts \
                 JOIN files f ON f.id = files_search_fts.rowid \
                 WHERE files_search_fts MATCH ?1 \
                   AND f.failed = 0 \
                   AND lower(COALESCE(f.path_search, f.path_text)) LIKE ?2 ESCAPE '\\' \
                 LIMIT 50",
            )
            .unwrap()
            .query_map(params![trigram_path_query("beach"), "%beach%"], |r| {
                r.get::<_, String>(3)
            })
            .unwrap()
            .map(Result::unwrap)
            .collect();
        assert!(
            plan.iter().any(|line| line.contains("files_search_fts")),
            "expected files_search_fts in plan: {plan:?}"
        );
    }
}
