//! Learn-from-corrections: token→folder co-occurrence memory over `restructure_feedback`. Additive confidence hint only; never re-routes a move.

use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;

use crate::util::sync::Mutex;
use fileid_sqlite::{params, Connection};

use super::restructure::{Confidence, ProposedMove};
use super::restructure_semantic::filename_tokens;

/// Feedback weight (one per applied file, per token) at which a move's destination counts as the user's learned habit and the move is upgraded to auto-confidence.
pub(crate) const FEEDBACK_AUTO_WEIGHT: i64 = 3;

fn dest_folder(dest: &Path) -> Option<&str> {
    dest.parent()
        .and_then(|p| p.file_name())
        .and_then(|n| n.to_str())
        .filter(|s| !s.is_empty())
}

/// Best-effort: a feedback write never fails an apply. Call only on a forward apply, never on undo.
pub(crate) fn record<'a>(
    conn: &Arc<Mutex<Connection>>,
    moves: impl Iterator<Item = (&'a Path, &'a Path)>,
    now: f64,
) {
    let mut counts: HashMap<String, HashMap<String, i64>> = HashMap::new();
    for (source, destination) in moves {
        let Some(folder) = dest_folder(destination) else {
            continue;
        };
        let tokens = filename_tokens(source);
        if tokens.is_empty() {
            continue;
        }
        let by_token = if let Some(entry) = counts.get_mut(folder) {
            entry
        } else {
            counts.entry(folder.to_string()).or_default()
        };
        for token in tokens {
            *by_token.entry(token).or_insert(0) += 1;
        }
    }
    if counts.is_empty() {
        return;
    }
    let mut conn = conn.lock();
    let Ok(tx) = conn.transaction() else {
        return;
    };
    if let Ok(mut stmt) = tx.prepare_cached(
        "INSERT INTO restructure_feedback (token, folder, weight, updated_at)
         VALUES (?1, ?2, ?4, ?3)
         ON CONFLICT(token, folder) DO UPDATE SET weight = weight + ?4, updated_at = ?3",
    ) {
        for (folder, by_token) in counts {
            for (token, delta) in by_token {
                let _ = stmt.execute(params![token, folder, now, delta]);
            }
        }
    }
    let _ = tx.commit();
}

/// Upgrades a planned Review move to Auto (with a note) when its filename tokens were filed into the same destination folder often enough. Never re-routes.
pub(crate) fn boost(conn: &Arc<Mutex<Connection>>, moves: &mut [ProposedMove]) {
    if !moves.iter().any(|m| matches!(m.confidence, Confidence::Review)) {
        return;
    }
    let weights: HashMap<String, HashMap<String, i64>> = {
        let conn = conn.lock();
        let Ok(mut stmt) = conn.prepare(
            "SELECT folder, token, SUM(weight)
             FROM restructure_feedback
             GROUP BY folder, token
             HAVING SUM(weight) >= ?1",
        ) else {
            return;
        };
        let Ok(rows) = stmt.query_map(params![FEEDBACK_AUTO_WEIGHT], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, i64>(2)?))
        }) else {
            return;
        };
        let mut map: HashMap<String, HashMap<String, i64>> = HashMap::new();
        for (folder, token, weight) in rows.flatten() {
            map.entry(folder).or_default().insert(token, weight);
        }
        map
    };
    if weights.is_empty() {
        return;
    }
    for m in moves.iter_mut() {
        // Review → Auto only: Ask-tier moves are explicitly unsure and need per-file consent, so feedback never upgrades them.
        if matches!(m.confidence, Confidence::Auto | Confidence::Ask) {
            continue;
        }
        let Some(folder) = dest_folder(&m.destination) else {
            continue;
        };
        let Some(folder_tokens) = weights.get(folder) else {
            continue;
        };
        let score = filename_tokens(&m.source)
            .into_iter()
            .filter_map(|token| folder_tokens.get(token.as_str()).copied())
            .max()
            .unwrap_or(0);
        if score >= FEEDBACK_AUTO_WEIGHT {
            m.confidence = Confidence::Auto;
            let note = "you've filed files like this here before";
            m.reason = Some(match m.reason.take() {
                Some(r) if !r.is_empty() => format!("{r}; {note}"),
                _ => format!("Learned from your filing — {note}"),
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn db() -> Arc<Mutex<Connection>> {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(
            "CREATE TABLE restructure_feedback (
                token TEXT NOT NULL, folder TEXT NOT NULL,
                weight INTEGER NOT NULL DEFAULT 1, updated_at DOUBLE NOT NULL DEFAULT 0,
                PRIMARY KEY (token, folder));",
        )
        .unwrap();
        Arc::new(Mutex::new(conn))
    }

    fn pm(id: i64, source: &str, dest: &str, conf: Confidence) -> ProposedMove {
        ProposedMove {
            file_id: id,
            source: source.into(),
            destination: dest.into(),
            category: String::new(),
            confidence: conf,
            reason: None,
        }
    }

    #[test]
    fn record_then_boost_upgrades_a_matching_move() {
        let db = db();
        let applied: Vec<(PathBuf, PathBuf)> = (0..3)
            .map(|i| {
                (
                    PathBuf::from(format!("/in/acme_invoice_{i}.pdf")),
                    PathBuf::from(format!("/lib/Invoices/acme_invoice_{i}.pdf")),
                )
            })
            .collect();
        record(&db, applied.iter().map(|(s, d)| (s.as_path(), d.as_path())), 0.0);

        let mut moves = vec![pm(
            99,
            "/in/acme_invoice_new.pdf",
            "/lib/Invoices/acme_invoice_new.pdf",
            Confidence::Review,
        )];
        boost(&db, &mut moves);
        assert_eq!(moves[0].confidence, Confidence::Auto, "filing history should upgrade the move");
        assert!(moves[0].reason.as_deref().unwrap_or("").contains("filed files like this"));
    }

    #[test]
    fn one_earlier_filing_is_not_enough_however_many_tokens_its_name_shares() {
        let db = db();
        record(&db, [(Path::new("/in/acme_invoice_march.pdf"), Path::new("/lib/Invoices/acme_invoice_march.pdf"))].into_iter(), 0.0);
        let mut moves = vec![pm(1, "/in/acme_invoice_march_copy.pdf", "/lib/Invoices/acme_invoice_march_copy.pdf", Confidence::Review)];
        boost(&db, &mut moves);
        assert_eq!(moves[0].confidence, Confidence::Review);
    }

    #[test]
    fn boost_leaves_unrelated_moves_alone() {
        let db = db();
        record(
            &db,
            [(
                Path::new("/in/acme_invoice_0.pdf"),
                Path::new("/lib/Invoices/acme_invoice_0.pdf"),
            )]
            .into_iter(),
            0.0,
        );
        let mut moves = vec![pm(1, "/in/trip_hawaii.mp4", "/lib/Videos/trip_hawaii.mp4", Confidence::Review)];
        boost(&db, &mut moves);
        assert_eq!(moves[0].confidence, Confidence::Review, "no feedback for this folder → unchanged");
    }

    #[test]
    fn boost_never_upgrades_an_ask_tier_move() {
        // Even with heavy filing history, an Ask move must stay Ask, or it would ride the bulk stored-plan apply without the per-file consent that tier requires.
        let db = db();
        let applied: Vec<(PathBuf, PathBuf)> = (0..5)
            .map(|i| {
                (
                    PathBuf::from(format!("/in/receipt_{i}.pdf")),
                    PathBuf::from(format!("/lib/Receipts/receipt_{i}.pdf")),
                )
            })
            .collect();
        record(&db, applied.iter().map(|(s, d)| (s.as_path(), d.as_path())), 0.0);

        let mut moves = vec![pm(
            42,
            "/in/receipt_new.pdf",
            "/lib/Receipts/receipt_new.pdf",
            Confidence::Ask,
        )];
        boost(&db, &mut moves);
        assert_eq!(
            moves[0].confidence,
            Confidence::Ask,
            "an Ask-tier move must never be auto-upgraded by feedback"
        );
    }

    #[test]
    fn record_accumulates_weight() {
        let db = db();
        let one = [(Path::new("/in/report_q1.pdf"), Path::new("/lib/Reports/report_q1.pdf"))];
        record(&db, one.into_iter(), 0.0);
        record(&db, one.into_iter(), 1.0);
        let w: i64 = db
            .lock()
            .query_row(
                "SELECT weight FROM restructure_feedback WHERE token='report' AND folder='Reports'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(w, 2, "re-recording the same token→folder bumps the weight");
    }
}
