//! Removing everything face grouping stored: the face vectors and boxes, the people built from them, the reviews and
//! suggestions about them, and the jobs that refresh them. Files, tags, text and picture search are untouched.

use crate::util::error::{Context as _, Result};
use fileid_sqlite::Connection;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Removed {
    pub faces: u64,
    pub people: u64,
}

/// Children before parents, so the deletes hold with foreign keys on.
const FACE_TABLES: [&str; 11] = [
    "face_refresh_backlog",
    "face_refresh_failures",
    "face_review_candidates",
    "face_assignment_assessed",
    "face_identity_constraints",
    "face_queue_dismissals",
    "face_merge_suggestions",
    "face_split_suggestions",
    "face_verifications",
    "face_adapters",
    "face_prints",
];

pub fn remove_all(conn: &Connection) -> Result<Removed> {
    let count = |table: &str| -> Result<u64> {
        let rows: i64 = conn.query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |row| row.get(0))?;
        Ok(rows.max(0) as u64)
    };
    let removed = Removed { faces: count("face_prints")?, people: count("persons")? };
    let tx = conn.unchecked_transaction()?;
    tx.execute("DELETE FROM catalog_observations WHERE id LIKE 'faceprint:%' OR person_id IS NOT NULL", [])
        .context("deleting face observations")?;
    for table in FACE_TABLES {
        tx.execute(&format!("DELETE FROM {table}"), []).with_context(|| format!("deleting {table}"))?;
    }
    tx.execute("DELETE FROM persons", []).context("deleting persons")?;
    tx.execute("DELETE FROM catalog_jobs WHERE kind = 'faceRefresh'", []).context("deleting the face refresh job")?;
    tx.execute("UPDATE files SET has_faces = 0 WHERE has_faces <> 0", []).context("clearing face flags")?;
    tx.commit().context("committing face data removal")?;
    Ok(removed)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn seeded() -> Connection {
        let conn = crate::db::test_support::memory_db();
        conn.execute_batch("PRAGMA foreign_keys = ON").unwrap();
        conn.execute_batch(
            "INSERT INTO files (id, path_text, path_hash, size_bytes, scanned_at, kind, extension, has_faces) VALUES (1, '/lib/a.jpg', 1, 1, 0, 'image', 'jpg', 1); \
             INSERT INTO tags (file_id, tag, source) VALUES (1, 'beach', 'auto'); \
             INSERT INTO clip_embeddings (file_id, embedding, model) VALUES (1, x'00', 'm'); \
             INSERT INTO persons (id, name, file_count, created_at) VALUES (1, 'Kim', 1, 0); \
             INSERT INTO face_prints (id, file_id, person_id, print_data, bbox) VALUES (1, 1, 1, x'00', '0,0,1,1'); \
             INSERT INTO face_verifications (person_a, person_b, same_person, confidence, vlm_model, verified_at) VALUES (1, 2, 0, 1.0, 'm', 0);",
        )
        .unwrap();
        conn
    }

    fn rows(conn: &Connection, table: &str) -> i64 {
        conn.query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |row| row.get(0)).unwrap()
    }

    #[test]
    fn removal_clears_faces_and_people_and_keeps_everything_else() {
        let conn = seeded();
        let removed = remove_all(&conn).unwrap();
        assert_eq!(removed, Removed { faces: 1, people: 1 });
        for table in ["face_prints", "persons", "face_verifications"] {
            assert_eq!(rows(&conn, table), 0, "{table}");
        }
        assert_eq!(rows(&conn, "files"), 1);
        assert_eq!(rows(&conn, "tags"), 1);
        assert_eq!(rows(&conn, "clip_embeddings"), 1);
        let flagged: i64 = conn.query_row("SELECT has_faces FROM files WHERE id = 1", [], |row| row.get(0)).unwrap();
        assert_eq!(flagged, 0);
    }

    #[test]
    fn removal_on_a_library_without_faces_is_a_no_op() {
        let conn = crate::db::test_support::memory_db();
        assert_eq!(remove_all(&conn).unwrap(), Removed { faces: 0, people: 0 });
    }
}
