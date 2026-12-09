//! Undo journal for ordinary People merges: one catalog operation of kind person_merge written in the merge's
//! transaction and undone through undoFaceReview. The JSON matches the retired Swift engine's `PersonMergeJournal`, so its
//! merges can still be undone; `candidates`, `runnerUpFaces`, `suggestions` and `splits` are additions its reader ignores.

use std::collections::BTreeMap;

use fileid_sqlite::{params, Connection};
use fileid_json::{json, Value};

use super::face_queues::{anchor, blank, id_list, journal, names, ordered, person_exists, person_json, queue_page, queue_refused};
use super::face_review::{recount, restore_candidate};
use crate::ipc::FaceReviewPage;

pub(crate) const KIND: &str = "person_merge";
pub(crate) const QUEUE: &str = "mergeUndo";
pub(crate) const LAST_TOKEN: &str = "lastPersonMerge";
const WINDOW: f64 = 86_400.0;
pub(crate) const CHANGED: &str = "This merge can't be undone any more because these people changed since.";

const VERDICT_COLUMNS: &str = "person_a, person_b, same_person, confidence, vlm_model, verified_at, face_a, face_b, file_a, bbox_a, file_b, bbox_b";

type Verdicts = BTreeMap<(i64, i64), Value>;

fn verdicts(conn: &Connection, pair: (i64, i64), source: i64) -> fileid_sqlite::Result<Verdicts> {
    let mut statement = conn.prepare(&format!(
        "SELECT {VERDICT_COLUMNS} FROM face_verifications \
         WHERE same_person=0 OR (person_a=?1 AND person_b=?2) OR person_a=?3 OR person_b=?3"
    ))?;
    statement
        .query_map(params![pair.0, pair.1, source], |row| {
            let (a, b): (i64, i64) = (row.get(0)?, row.get(1)?);
            Ok((
                (a, b),
                json!({
                    "personA": a,
                    "personB": b,
                    "samePerson": row.get::<_, i64>(2)?,
                    "confidence": row.get::<_, f64>(3)?,
                    "model": row.get::<_, String>(4)?,
                    "verifiedAt": row.get::<_, f64>(5)?,
                    "faceA": row.get::<_, Option<i64>>(6)?,
                    "faceB": row.get::<_, Option<i64>>(7)?,
                    "fileA": row.get::<_, Option<i64>>(8)?,
                    "bboxA": row.get::<_, Option<String>>(9)?,
                    "fileB": row.get::<_, Option<i64>>(10)?,
                    "bboxB": row.get::<_, Option<String>>(11)?,
                }),
            ))
        })?
        .collect()
}

/// Take it first, run the merge, then `record` it in the same transaction.
pub(crate) struct Pending {
    target: i64,
    source: i64,
    keep: Value,
    other: Value,
    faces: Vec<i64>,
    anchor_file: Option<i64>,
    verdicts: Verdicts,
    candidates: Vec<Value>,
    runner_up_faces: Vec<i64>,
    suggestions: Vec<Value>,
    splits: Vec<Value>,
}

fn pending_candidates(conn: &Connection, source: i64) -> fileid_sqlite::Result<Vec<Value>> {
    let mut statement = conn.prepare(
        "SELECT face_id,person_id,score,reason,runner_up_person_id,runner_up_score,namespace,created_at \
         FROM face_review_candidates WHERE person_id=?1 ORDER BY face_id",
    )?;
    statement
        .query_map([source], |row| {
            Ok(json!({
                "faceID": row.get::<_, i64>(0)?,
                "personID": row.get::<_, i64>(1)?,
                "score": row.get::<_, f64>(2)?,
                "reason": row.get::<_, String>(3)?,
                "runnerUpPersonID": row.get::<_, Option<i64>>(4)?,
                "runnerUpScore": row.get::<_, Option<f64>>(5)?,
                "namespace": row.get::<_, String>(6)?,
                "createdAt": row.get::<_, f64>(7)?,
            }))
        })?
        .collect()
}

pub(super) fn pending_suggestions(conn: &Connection, source: i64) -> fileid_sqlite::Result<Vec<Value>> {
    let mut statement = conn.prepare(
        "SELECT person_id,other_person_id,score,namespace,created_at FROM face_merge_suggestions \
         WHERE person_id=?1 OR other_person_id=?1 ORDER BY person_id,other_person_id",
    )?;
    statement
        .query_map([source], |row| {
            Ok(json!({
                "personID": row.get::<_, i64>(0)?,
                "otherPersonID": row.get::<_, i64>(1)?,
                "score": row.get::<_, f64>(2)?,
                "namespace": row.get::<_, String>(3)?,
                "createdAt": row.get::<_, f64>(4)?,
            }))
        })?
        .collect()
}

pub(super) fn pending_splits(conn: &Connection, source: i64) -> fileid_sqlite::Result<Vec<Value>> {
    let mut statement =
        conn.prepare("SELECT person_id,score,keep_json,split_json,namespace,created_at FROM face_split_suggestions WHERE person_id=?1")?;
    statement
        .query_map([source], |row| {
            Ok(json!({
                "personID": row.get::<_, i64>(0)?,
                "score": row.get::<_, f64>(1)?,
                "keepJSON": row.get::<_, String>(2)?,
                "splitJSON": row.get::<_, String>(3)?,
                "namespace": row.get::<_, String>(4)?,
                "createdAt": row.get::<_, f64>(5)?,
            }))
        })?
        .collect()
}

fn runner_up_faces(conn: &Connection, source: i64) -> fileid_sqlite::Result<Vec<i64>> {
    let mut statement = conn.prepare("SELECT face_id FROM face_review_candidates WHERE runner_up_person_id=?1 ORDER BY face_id")?;
    statement.query_map([source], |row| row.get(0))?.collect()
}

pub(crate) fn begin(conn: &Connection, target: i64, source: i64) -> fileid_sqlite::Result<Option<Pending>> {
    let (Some(keep), Some(other)) = (person_json(conn, target)?, person_json(conn, source)?) else { return Ok(None) };
    let faces = {
        let mut statement = conn.prepare("SELECT id FROM face_prints WHERE person_id=?1 ORDER BY id")?;
        statement.query_map([source], |row| row.get(0))?.collect::<fileid_sqlite::Result<_>>()?
    };
    Ok(Some(Pending {
        target,
        source,
        keep,
        other,
        faces,
        anchor_file: anchor(conn, target)?.map(|found| found.file),
        verdicts: verdicts(conn, ordered(target, source), source)?,
        candidates: pending_candidates(conn, source)?,
        runner_up_faces: runner_up_faces(conn, source)?,
        suggestions: pending_suggestions(conn, source)?,
        splits: pending_splits(conn, source)?,
    }))
}

impl Pending {
    pub(crate) fn record(self, conn: &Connection, at: f64) -> fileid_sqlite::Result<String> {
        let now = verdicts(conn, ordered(self.target, self.source), self.source)?;
        let replaced: Vec<Value> =
            self.verdicts.into_iter().filter(|(key, verdict)| now.get(key) != Some(verdict)).map(|(_, verdict)| verdict).collect();
        let before = json!({
            "resolution": "merge",
            "personID": self.target,
            "otherPersonID": self.source,
            "other": self.other,
            "keepNames": names(&self.keep),
            "keepUnknown": self.keep["is_unknown"],
            "keepRepresentative": self.keep["representative_face_id"],
            "verifications": replaced,
            "candidates": self.candidates,
            "runnerUpFaces": self.runner_up_faces,
            "suggestions": self.suggestions,
            "splits": self.splits,
        });
        let after = json!({"resolution": "merge", "personID": self.target, "otherPersonID": self.source, "faceIDs": self.faces});
        journal(conn, KIND, self.anchor_file, &before, &after, at)
    }
}

fn movable(conn: &Connection, faces: &[i64], keep: i64) -> fileid_sqlite::Result<Vec<i64>> {
    let mut statement =
        conn.prepare("SELECT id FROM face_prints WHERE person_id=?1 AND id IN (SELECT value FROM json_each(?2)) ORDER BY id")?;
    statement
        .query_map(params![keep, fileid_json::to_string(faces).unwrap_or_else(|_| "[]".into())], |row| row.get(0))?
        .collect()
}

fn undoable(conn: &Connection, after: &Value) -> fileid_sqlite::Result<Option<(i64, i64, Vec<i64>)>> {
    let (Some(keep), Some(other)) = (after["personID"].as_i64(), after["otherPersonID"].as_i64()) else { return Ok(None) };
    if person_exists(conn, other)? {
        return Ok(None);
    }
    let faces = id_list(&after["faceIDs"]);
    let back = movable(conn, &faces, keep)?;
    if !faces.is_empty() && back.is_empty() {
        return Ok(None);
    }
    Ok(Some((keep, other, back)))
}

pub(crate) fn latest(conn: &Connection, at: f64) -> fileid_sqlite::Result<Option<(String, i64, i64)>> {
    let rows: Vec<(String, String)> = {
        let mut statement = conn.prepare(
            "SELECT o.id, c.after_json FROM catalog_operations o JOIN catalog_corrections c ON c.id=o.id \
             WHERE o.state='completed' AND c.kind=?1 AND o.created_at>=?2 ORDER BY o.created_at DESC, o.rowid DESC LIMIT 50",
        )?;
        statement.query_map(params![KIND, at - WINDOW], |row| Ok((row.get(0)?, row.get(1)?)))?.collect::<fileid_sqlite::Result<_>>()?
    };
    for (id, after) in rows {
        let Ok(after) = fileid_json::from_str::<Value>(&after) else { continue };
        if let Some((keep, other, _)) = undoable(conn, &after)? {
            return Ok(Some((id, keep, other)));
        }
    }
    Ok(None)
}

pub(crate) fn offered(conn: &Connection, at: f64) -> fileid_sqlite::Result<i64> {
    Ok(latest(conn, at)?.is_some() as i64)
}

pub(crate) fn list(conn: &Connection, request: &str, at: f64) -> fileid_sqlite::Result<FaceReviewPage> {
    let found = latest(conn, at)?;
    Ok(FaceReviewPage {
        total: found.is_some() as i64,
        person_id: found.as_ref().map(|found| found.1),
        other_person_id: found.as_ref().map(|found| found.2),
        operation_id: found.map(|found| found.0),
        ..queue_page(request, "list", "ok", QUEUE)
    })
}

/// Puts back the merge and split suggestions the merge cascaded away with `other`.
pub(super) fn restore_pending(conn: &Connection, other: i64, before: &Value, at: f64) -> fileid_sqlite::Result<()> {
    for suggestion in before["suggestions"].as_array().into_iter().flatten() {
        let (Some(a), Some(b)) = (suggestion["personID"].as_i64(), suggestion["otherPersonID"].as_i64()) else { continue };
        let both_exist: bool = conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM persons WHERE id=?1) AND EXISTS(SELECT 1 FROM persons WHERE id=?2)",
            [a, b],
            |row| row.get::<_, bool>(0),
        )?;
        if both_exist {
            conn.execute(
                "INSERT OR IGNORE INTO face_merge_suggestions(person_id,other_person_id,score,namespace,created_at) VALUES(?1,?2,?3,?4,?5)",
                params![a, b, suggestion["score"].as_f64().unwrap_or(0.0), suggestion["namespace"].as_str().unwrap_or_default(), suggestion["createdAt"].as_f64().unwrap_or(at)],
            )?;
        }
    }
    for split in before["splits"].as_array().into_iter().flatten() {
        conn.execute(
            "INSERT OR IGNORE INTO face_split_suggestions(person_id,score,keep_json,split_json,namespace,created_at) VALUES(?1,?2,?3,?4,?5,?6)",
            params![
                other,
                split["score"].as_f64().unwrap_or(0.0),
                split["keepJSON"].as_str().unwrap_or("[]"),
                split["splitJSON"].as_str().unwrap_or("[]"),
                split["namespace"].as_str().unwrap_or_default(),
                split["createdAt"].as_f64().unwrap_or(at)
            ],
        )?;
    }
    Ok(())
}

pub(crate) fn undo(conn: &Connection, request: &str, before: &Value, after: &Value, at: f64) -> fileid_sqlite::Result<FaceReviewPage> {
    let Some((keep, other, faces)) = undoable(conn, after)? else {
        return Ok(FaceReviewPage { total: offered(conn, at)?, ..queue_refused(request, "undo", QUEUE, CHANGED) });
    };
    let row = &before["other"];
    conn.execute(
        "INSERT INTO persons(id,name,title,first_name,middle_name,last_name,suffix,is_unknown,created_at,representative_face_id,file_count,anchor_radius,last_clustered_at) \
         VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,0,?11,?12)",
        params![
            other,
            row["name"].as_str(),
            row["title"].as_str(),
            row["first_name"].as_str(),
            row["middle_name"].as_str(),
            row["last_name"].as_str(),
            row["suffix"].as_str(),
            row["is_unknown"].as_i64().unwrap_or(0),
            row["created_at"].as_f64().unwrap_or(at),
            row["representative_face_id"].as_i64(),
            row["anchor_radius"].as_f64(),
            row["last_clustered_at"].as_f64()
        ],
    )?;
    conn.execute(
        "UPDATE face_prints SET person_id=?1 WHERE person_id=?2 AND id IN (SELECT value FROM json_each(?3))",
        params![other, keep, fileid_json::to_string(&faces).unwrap_or_else(|_| "[]".into())],
    )?;
    let kept: Vec<Option<String>> = before["keepNames"].as_array().into_iter().flatten().map(|name| name.as_str().map(str::to_string)).collect();
    if blank(&kept)
        && let Some(current) = person_json(conn, keep)?
        && names(&current) == names(row)
    {
        conn.execute(
            "UPDATE persons SET name=NULL,title=NULL,first_name=NULL,middle_name=NULL,last_name=NULL,suffix=NULL,is_unknown=?1 WHERE id=?2",
            params![before["keepUnknown"].as_i64().unwrap_or(0), keep],
        )?;
    }
    let pair = ordered(keep, other);
    conn.execute(
        "DELETE FROM face_verifications WHERE person_a=?1 AND person_b=?2 AND same_person=1 AND vlm_model='user-merged'",
        params![pair.0, pair.1],
    )?;
    for verdict in before["verifications"].as_array().into_iter().flatten() {
        conn.execute(
            &format!("INSERT OR IGNORE INTO face_verifications({VERDICT_COLUMNS}) VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12)"),
            params![
                verdict["personA"].as_i64(),
                verdict["personB"].as_i64(),
                verdict["samePerson"].as_i64().unwrap_or(0),
                verdict["confidence"].as_f64().unwrap_or(1.0),
                verdict["model"].as_str().unwrap_or_default(),
                verdict["verifiedAt"].as_f64().unwrap_or(0.0),
                verdict["faceA"].as_i64(),
                verdict["faceB"].as_i64(),
                verdict["fileA"].as_i64(),
                verdict["bboxA"].as_str(),
                verdict["fileB"].as_i64(),
                verdict["bboxB"].as_str()
            ],
        )?;
    }
    for candidate in before["candidates"].as_array().into_iter().flatten() {
        let Some(face) = candidate["faceID"].as_i64() else { continue };
        let open: bool = conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM face_prints WHERE id=?1 AND person_id IS NULL) \
                AND NOT EXISTS(SELECT 1 FROM face_review_candidates WHERE face_id=?1)",
            [face],
            |row| row.get(0),
        )?;
        if open {
            restore_candidate(conn, face, candidate)?;
        }
    }
    for face in id_list(&before["runnerUpFaces"]) {
        conn.execute("UPDATE face_review_candidates SET runner_up_person_id=?1 WHERE face_id=?2 AND runner_up_person_id IS NULL", params![other, face])?;
    }
    restore_pending(conn, other, before, at)?;
    if let Some(representative) = before["keepRepresentative"].as_i64() {
        conn.execute(
            "UPDATE persons SET representative_face_id=?1 WHERE id=?2 AND EXISTS(SELECT 1 FROM face_prints WHERE id=?1 AND person_id=?2)",
            params![representative, keep],
        )?;
    }
    recount(conn, keep)?;
    recount(conn, other)?;
    Ok(FaceReviewPage {
        person_id: Some(keep),
        other_person_id: Some(other),
        total: offered(conn, at)?,
        ..queue_page(request, "undo", "ok", QUEUE)
    })
}

#[cfg(test)]
#[path = "person_merge_tests.rs"]
mod tests;
