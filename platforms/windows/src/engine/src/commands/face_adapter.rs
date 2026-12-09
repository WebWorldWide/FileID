//! Personal face adapter: trains `pipeline::face_adapter` on the user's own confirmations in the catalog and hands the
//! result to face grouping. Off unless `personalFaceAdapter` is true in `app-settings.json` (or `FILEID_FACE_ADAPTER=1`).
//!
//! Confirmations are people the user named, faces they accepted or assigned by hand, and "not this person" verdicts and
//! review constraints. An adapter belongs to one embedder (`embedding_model` and `processing_version`); a different
//! embedder never sees it. A stored adapter is reused until the evidence changes.

use std::collections::HashMap;

use crate::util::sync::Mutex;
use fileid_sqlite::{params, Connection, OptionalExtension};
use crate::util::sha256::Sha256;

use crate::pipeline::face_adapter::{self, Adapter, Config, TrainingSet};
use crate::util::hex;

const SETTING: &str = "personalFaceAdapter";
const ENVIRONMENT: &str = "FILEID_FACE_ADAPTER";
const EVIDENCE_VERSION: &str = "face-adapter-evidence-1";
const MAX_FACES_PER_GROUP: usize = 60;
const MAX_TRAINING_FACES: usize = 6_000;

fn flag(value: &str) -> bool {
    matches!(value.trim(), "1" | "true")
}

pub(crate) fn enabled() -> bool {
    if let Ok(value) = std::env::var(ENVIRONMENT) {
        return flag(&value);
    }
    let Ok(path) = crate::paths::app_settings_path() else { return false };
    let Ok(raw) = std::fs::read_to_string(path) else { return false };
    fileid_json::from_str::<fileid_json::Value>(&raw)
        .ok()
        .and_then(|value| value.get(SETTING).and_then(fileid_json::Value::as_bool))
        .unwrap_or(false)
}

fn decode(blob: &[u8]) -> Option<Vec<f32>> {
    if blob.is_empty() || blob.len() % 4 != 0 {
        return None;
    }
    let vector: Vec<f32> = blob.as_chunks::<4>().0.iter().map(|c| f32::from_le_bytes(*c)).collect();
    let norm = vector.iter().map(|v| v * v).sum::<f32>().sqrt();
    (norm.is_finite() && norm > f32::MIN_POSITIVE && vector.iter().all(|v| v.is_finite()))
        .then(|| vector.into_iter().map(|v| v / norm).collect())
}

struct Evidence {
    set: TrainingSet,
    digest: String,
}

struct Builder<'a> {
    conn: &'a Connection,
    model: &'a str,
    processing: &'a str,
    set: TrainingSet,
    face_ids: Vec<i64>,
    groups: HashMap<String, u32>,
    singles: HashMap<i64, u32>,
}

impl Builder<'_> {
    fn group(&mut self, key: String) -> u32 {
        let next = self.groups.len() as u32;
        *self.groups.entry(key).or_insert(next)
    }

    /// One face as its own unconfirmed group, so a verdict about it is a negative and never a positive.
    fn lone_face(&mut self, file: Option<i64>, bbox: Option<String>, face: Option<i64>) -> fileid_sqlite::Result<Option<u32>> {
        let columns = "SELECT id, arcface_embedding FROM face_prints WHERE COALESCE(excluded,0)=0 \
                       AND embedding_model=?1 AND processing_version=?2 AND length(arcface_embedding)>0";
        let by_location = match (file, bbox) {
            (Some(file), Some(bbox)) => self
                .conn
                .query_row(&format!("{columns} AND file_id=?3 AND bbox=?4"), params![self.model, self.processing, file, bbox], |r| {
                    Ok((r.get::<_, i64>(0)?, r.get::<_, Vec<u8>>(1)?))
                })
                .optional()?,
            _ => None,
        };
        let found = match (by_location, face) {
            (Some(found), _) => Some(found),
            (None, Some(face)) => self
                .conn
                .query_row(&format!("{columns} AND id=?3"), params![self.model, self.processing, face], |r| {
                    Ok((r.get::<_, i64>(0)?, r.get::<_, Vec<u8>>(1)?))
                })
                .optional()?,
            (None, None) => None,
        };
        let Some((id, blob)) = found else { return Ok(None) };
        if let Some(group) = self.singles.get(&id) {
            return Ok(Some(*group));
        }
        let Some(vector) = decode(&blob) else { return Ok(None) };
        let group = self.group(format!("face:{id}"));
        self.singles.insert(id, group);
        self.face_ids.push(id);
        self.set.faces.push(vector);
        self.set.group.push(group);
        self.set.confirmed.insert(group, false);
        Ok(Some(group))
    }

    fn add_apart(&mut self, a: Option<u32>, b: Option<u32>) {
        if let (Some(a), Some(b)) = (a, b)
            && a != b
        {
            self.set.apart.push((a, b));
        }
    }
}

fn person_key(name: Option<String>, first: Option<String>, middle: Option<String>, last: Option<String>) -> Option<String> {
    let clean = |value: Option<String>| value.map(|v| v.trim().to_lowercase()).filter(|v| !v.is_empty());
    if let Some(name) = clean(name) {
        return Some(format!("name:{name}"));
    }
    let parts: Vec<String> = [first, middle, last].into_iter().filter_map(clean).collect();
    (!parts.is_empty()).then(|| format!("name:{}", parts.join(" ")))
}

fn load_evidence(conn: &Connection, model: &str, processing: &str, min_quality: f64) -> fileid_sqlite::Result<Evidence> {
    let mut builder = Builder {
        conn,
        model,
        processing,
        set: TrainingSet::default(),
        face_ids: Vec::new(),
        groups: HashMap::new(),
        singles: HashMap::new(),
    };
    let mut per_group: HashMap<u32, usize> = HashMap::new();

    let mut statement = conn.prepare(
        "SELECT fp.id, fp.person_id, fp.arcface_embedding, p.name, p.first_name, p.middle_name, p.last_name, \
                COALESCE((SELECT a.outcome IN ('accepted','manual') FROM face_assignment_assessed a WHERE a.face_id=fp.id), 0) \
         FROM face_prints fp JOIN persons p ON p.id=fp.person_id \
         WHERE COALESCE(p.is_unknown,0)=0 AND COALESCE(fp.excluded,0)=0 AND length(fp.arcface_embedding)>0 \
           AND fp.embedding_model=?1 AND fp.processing_version=?2 AND COALESCE(fp.face_quality,0)>=?3 ORDER BY fp.id",
    )?;
    let mut rows = statement.query(params![model, processing, min_quality])?;
    while let Some(row) = rows.next()? {
        let accepted = row.get::<_, i64>(7)? != 0;
        let Some(key) = person_key(row.get(3)?, row.get(4)?, row.get(5)?, row.get(6)?)
            .or_else(|| accepted.then(|| format!("person:{}", row.get::<_, i64>(1).unwrap_or(0))))
        else {
            continue;
        };
        let Some(vector) = decode(&row.get::<_, Vec<u8>>(2)?) else { continue };
        let group = builder.group(key);
        let seen = per_group.entry(group).or_default();
        if *seen >= MAX_FACES_PER_GROUP || builder.set.faces.len() >= MAX_TRAINING_FACES {
            continue;
        }
        *seen += 1;
        builder.face_ids.push(row.get(0)?);
        builder.set.faces.push(vector);
        builder.set.group.push(group);
        builder.set.confirmed.insert(group, true);
    }
    drop(rows);
    drop(statement);

    type Side = (Option<i64>, Option<i64>, Option<String>);
    let mut statement = conn.prepare(
        "SELECT face_a, file_a, bbox_a, face_b, file_b, bbox_b FROM face_verifications WHERE same_person=0 \
         ORDER BY verified_at, person_a, person_b",
    )?;
    let verdicts: Vec<(Side, Side)> = statement
        .query_map([], |r| Ok(((r.get(0)?, r.get(1)?, r.get(2)?), (r.get(3)?, r.get(4)?, r.get(5)?))))?
        .collect::<fileid_sqlite::Result<_>>()?;
    drop(statement);
    for ((face_a, file_a, bbox_a), (face_b, file_b, bbox_b)) in verdicts {
        let a = builder.lone_face(file_a, bbox_a, face_a)?;
        let b = builder.lone_face(file_b, bbox_b, face_b)?;
        builder.add_apart(a, b);
    }
    let mut statement = conn.prepare("SELECT file_id, bbox, anchor_file_id, anchor_bbox FROM face_identity_constraints ORDER BY id")?;
    let constraints: Vec<(i64, String, i64, String)> =
        statement.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?.collect::<fileid_sqlite::Result<_>>()?;
    drop(statement);
    for (file, bbox, anchor_file, anchor_bbox) in constraints {
        let a = builder.lone_face(Some(file), Some(bbox), None)?;
        let b = builder.lone_face(Some(anchor_file), Some(anchor_bbox), None)?;
        builder.add_apart(a, b);
    }

    let mut hasher = Sha256::new();
    hasher.update(EVIDENCE_VERSION.as_bytes());
    hasher.update(model.as_bytes());
    hasher.update(processing.as_bytes());
    for (id, group) in builder.face_ids.iter().zip(&builder.set.group) {
        hasher.update(id.to_le_bytes());
        hasher.update(group.to_le_bytes());
    }
    for (a, b) in &builder.set.apart {
        hasher.update(a.to_le_bytes());
        hasher.update(b.to_le_bytes());
    }
    Ok(Evidence { set: builder.set, digest: hex::encode(hasher.finalize()) })
}

enum Stored {
    Adapter(Adapter),
    NoAdapter,
}

/// What was saved for exactly this evidence; `None` when nothing was saved or the evidence has changed since.
fn stored(conn: &Connection, model: &str, processing: &str, digest: &str) -> Option<Stored> {
    let (evidence, weights): (String, Vec<u8>) = conn
        .query_row(
            "SELECT evidence, weights FROM face_adapters WHERE embedding_model=?1 AND processing_version=?2",
            params![model, processing],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()
        .ok()??;
    (evidence == digest).then(|| Adapter::from_bytes(&weights).map_or(Stored::NoAdapter, Stored::Adapter))
}

fn remember(conn: &Connection, model: &str, processing: &str, digest: &str, trained: Option<&face_adapter::Trained>) {
    let (weights, pairs) = match trained {
        Some(t) => (t.adapter.to_bytes(), t.positive_pairs as i64),
        None => (Vec::new(), 0),
    };
    let written = conn.execute(
        "INSERT OR REPLACE INTO face_adapters(embedding_model,processing_version,evidence,weights,positive_pairs,trained_at) \
         VALUES(?1,?2,?3,?4,?5,?6)",
        params![model, processing, digest, weights, pairs, super::face_review::now()],
    );
    if let Err(error) = written {
        fileid_log::warn!(?error, "personal face adapter could not be saved");
    }
}

/// The adapter for this embedder, trained or reloaded from the catalog; `None` when the feature is off, the evidence is
/// too thin or an adapter fitted on part of it did not help on the rest. The catalog lock is not held while training.
pub(crate) fn prepare(db: &Mutex<Connection>, model: &str, processing: &str, min_quality: f64) -> Option<Adapter> {
    if !enabled() {
        return None;
    }
    train_or_reuse(db, model, processing, min_quality)
}

fn train_or_reuse(db: &Mutex<Connection>, model: &str, processing: &str, min_quality: f64) -> Option<Adapter> {
    let evidence = match load_evidence(&db.lock(), model, processing, min_quality) {
        Ok(evidence) => evidence,
        Err(error) => {
            fileid_log::warn!(?error, "personal face adapter evidence could not be read");
            return None;
        }
    };
    if let Some(known) = stored(&db.lock(), model, processing, &evidence.digest) {
        return match known {
            Stored::Adapter(adapter) => Some(adapter),
            Stored::NoAdapter => None,
        };
    }
    let started = std::time::Instant::now();
    let trained = face_adapter::train(&evidence.set, &Config::default());
    match &trained {
        Some(t) => fileid_log::info!(
            positive_pairs = t.positive_pairs,
            faces = evidence.set.faces.len(),
            seconds = started.elapsed().as_secs_f64(),
            "[FACES] personal adapter trained"
        ),
        None => fileid_log::info!(faces = evidence.set.faces.len(), "[FACES] personal adapter not adopted"),
    }
    remember(&db.lock(), model, processing, &evidence.digest, trained.as_ref());
    trained.map(|t| t.adapter)
}

pub(crate) fn adapt(adapter: Option<&Adapter>, vectors: Vec<Vec<f32>>) -> Vec<Vec<f32>> {
    match adapter {
        Some(adapter) => vectors.iter().map(|v| adapter.apply(v)).collect(),
        None => vectors,
    }
}

#[cfg(test)]
#[path = "face_adapter_tests.rs"]
mod tests;
