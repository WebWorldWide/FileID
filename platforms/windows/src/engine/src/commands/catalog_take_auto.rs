//! Zero-setup Best Takes: groups of tries from capture time + CLIP + pHash (near_duplicate_grouping with TAKES/CLIPS
//! thresholds), cached model-free scores and Keep all / Skip choices.

use crate::util::hex;
use crate::models::face_geometry::Detection;
use crate::ipc::{
    CatalogTakeAutoGroup, CatalogTakeBox, CatalogTakeDecision, CatalogTakeGoalRanking, CatalogTakeQuality,
    CatalogTakeShot,
};
use crate::pipeline::near_duplicate_grouping::{self as ndg, Item, Thresholds, CLIPS, TAKES};
use crate::util::content_hash::FULL_HASH_MAX_BYTES;
use crate::pipeline::take_scoring::{self, Box2, Face, Luma, Shot, Signals};
use crate::util::error::{ensure, format_err, Result};
use fileid_sqlite::{params, Connection, OptionalExtension};
use crate::util::sha256::Sha256;
use std::collections::{HashMap, HashSet};
use std::path::Path;

pub const MAX_SCORED_FILES: usize = 800;

struct Row1 {
    id: i64,
    path: String,
    time: f64,
    phash: Option<u64>,
    kind: String,
    content: Option<(Vec<u8>, i64)>,
}

/// The one rule for "the same file" in every take path: stored hash and size, only for files small enough to be hashed
/// in full (larger files store a sampled hash two different files can share).
pub(super) fn content_identity(hash: Option<Vec<u8>>, size: Option<i64>) -> Option<(Vec<u8>, i64)> {
    match (hash, size) {
        (Some(hash), Some(size)) if (0..=FULL_HASH_MAX_BYTES as i64).contains(&size) => Some((hash, size)),
        _ => None,
    }
}

/// Copies of one file are one try: keep the earliest, then first by path, per content identity. Never the lowest id:
/// ids follow the order files finish scanning.
fn distinct_contents<'a>(members: Vec<&'a Item>, contents: &HashMap<i64, (Vec<u8>, i64)>) -> Vec<&'a Item> {
    let mut ordered: Vec<&Item> = members.clone();
    crate::util::sort::sort_by(&mut ordered, |a, b| {
        a.time.unwrap_or(f64::INFINITY).total_cmp(&b.time.unwrap_or(f64::INFINITY)).then_with(|| a.path.cmp(&b.path)).then(a.id.cmp(&b.id))
    });
    let mut seen: HashSet<&(Vec<u8>, i64)> = HashSet::new();
    let mut keep: HashSet<i64> = HashSet::new();
    for member in ordered {
        match contents.get(&member.id) {
            Some(content) if !seen.insert(content) => {}
            _ => {
                keep.insert(member.id);
            }
        }
    }
    members.into_iter().filter(|m| keep.contains(&m.id)).collect()
}

pub const MAX_PAGE: usize = 100;

/// Validates a request's `offset` and `limit` (default one page of 100) for the take-group lists.
pub fn page_bounds(offset: Option<i64>, limit: Option<usize>) -> Result<(usize, usize)> {
    let limit = limit.unwrap_or(MAX_PAGE);
    ensure!((1..=MAX_PAGE).contains(&limit), "Invalid take group limit");
    let offset = usize::try_from(offset.unwrap_or(0)).map_err(|_| format_err!("Invalid take group offset"))?;
    Ok((offset, limit))
}

pub fn discover(conn: &Connection, offset: usize, limit: usize) -> Result<Vec<CatalogTakeAutoGroup>> {
    let mut statement = conn.prepare(
        "SELECT f.id, f.path_text, f.created_at, f.phash, f.kind, f.content_hash, f.size_bytes FROM files f
         WHERE f.kind IN ('image','video') AND f.failed=0 AND f.created_at IS NOT NULL
           AND f.id NOT IN (SELECT derived_id FROM catalog_assets)
           AND f.id NOT IN (SELECT file_id FROM catalog_event_files)
         ORDER BY f.created_at, f.path_text, f.id",
    )?;
    let rows: Vec<Row1> = statement
        .query_map([], |r| {
            Ok(Row1 {
                id: r.get(0)?,
                path: r.get(1)?,
                time: r.get(2)?,
                phash: r.get::<_, Option<i64>>(3)?.map(|p| p as u64),
                kind: r.get(4)?,
                content: content_identity(r.get(5)?, r.get(6)?),
            })
        })?
        .collect::<fileid_sqlite::Result<_>>()?;
    let contents: HashMap<i64, (Vec<u8>, i64)> =
        rows.iter().filter_map(|r| r.content.clone().map(|c| (r.id, c))).collect();
    let mut groups = Vec::new();
    for (kind, limits) in [("image", &TAKES), ("video", &CLIPS)] {
        let subset: Vec<&Row1> = rows.iter().filter(|r| r.kind == kind && r.time.is_finite()).collect();
        let embeddings = load_embeddings(conn, &candidate_ids(&subset, limits))?;
        let items: Vec<Item> = subset
            .iter()
            .map(|r| Item {
                id: r.id,
                path: r.path.clone(),
                time: Some(r.time),
                phash: r.phash,
                embedding: embeddings.get(&r.id).cloned(),
            })
            .collect();
        let aligned: HashMap<i64, Item> = ndg::align_sidecar_times(&items).into_iter().map(|i| (i.id, i)).collect();
        for group in ndg::groups_with(&items, limits) {
            let members: Vec<&Item> = group.members.iter().filter_map(|id| aligned.get(id)).collect();
            let members = distinct_contents(members, &contents);
            let shots = shots(&members);
            if shots.len() < 2 {
                continue;
            }
            let primaries: Vec<&Vec<f32>> =
                shots.iter().filter_map(|s| aligned.get(&s.primary_file_id).and_then(|i| i.embedding.as_ref())).collect();
            let mut similarity = 1.0f32;
            for pair in primaries.windows(2) {
                similarity = similarity.min(ndg::cosine(pair[0], pair[1]));
            }
            let mut ids: Vec<i64> = members.iter().map(|m| m.id).collect();
            ids.sort_unstable();
            groups.push(CatalogTakeAutoGroup {
                group_key: key(&ids),
                kind: if kind == "image" { "photos" } else { "videos" }.into(),
                status: "open".into(),
                captured_at: members.iter().filter_map(|m| m.time).fold(0.0, f64::max),
                similarity: take_scoring::round4(similarity.clamp(0.0, 1.0) as f64),
                shots: shots.into_iter().take(100).collect(),
                relation: None,
                evidence: None,
            });
        }
    }
    let visible = apply_decisions(conn, groups)?;
    let newest = visible.iter().map(|g| g.captured_at).fold(0.0, f64::max);
    Ok(rank(visible, newest).into_iter().skip(offset).take(limit).collect())
}

pub fn apply_decisions(conn: &Connection, groups: Vec<CatalogTakeAutoGroup>) -> Result<Vec<CatalogTakeAutoGroup>> {
    let mut decisions: Vec<(String, HashSet<i64>)> = Vec::new();
    let mut statement = conn.prepare("SELECT decision,file_ids_json FROM take_group_decisions")?;
    for row in statement.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))? {
        let (decision, json) = row?;
        if let Ok(ids) = fileid_json::from_str::<Vec<i64>>(&json) {
            decisions.push((decision, ids.into_iter().collect()));
        }
    }
    let mut visible = Vec::new();
    for mut group in groups {
        let ids: HashSet<i64> = group.file_ids().into_iter().collect();
        if decisions.iter().any(|(d, set)| d == "keepAll" && ids.is_subset(set)) {
            continue;
        }
        if decisions.iter().any(|(d, set)| d == "skip" && ids.is_subset(set)) {
            group.status = "skipped".into();
        }
        visible.push(group);
    }
    Ok(visible)
}

/// 0.6 × size (saturating at 12 tries) + 0.4 × recency (half-life 14 days before the newest group); skipped last.
pub fn rank(mut groups: Vec<CatalogTakeAutoGroup>, newest: f64) -> Vec<CatalogTakeAutoGroup> {
    let value = |g: &CatalogTakeAutoGroup| {
        let size = g.shots.len().min(12) as f64 / 12.0;
        let age_days = (newest - g.captured_at).max(0.0) / 86_400.0;
        0.6 * size + 0.4 * 0.5f64.powf(age_days / 14.0)
    };
    groups.sort_by(|a, b| {
        (a.status == "skipped")
            .cmp(&(b.status == "skipped"))
            .then(value(b).total_cmp(&value(a)))
            .then(b.captured_at.total_cmp(&a.captured_at))
            .then(a.group_key.cmp(&b.group_key))
    });
    groups
}

fn candidate_ids(rows: &[&Row1], limits: &Thresholds) -> Vec<i64> {
    let mut ids = HashSet::new();
    for pair in rows.windows(2) {
        if pair[1].time - pair[0].time <= limits.max_gap_seconds {
            ids.insert(pair[0].id);
            ids.insert(pair[1].id);
        }
    }
    let mut stems: HashMap<String, Vec<i64>> = HashMap::new();
    for row in rows {
        stems.entry(ndg::stem(&row.path)).or_default().push(row.id);
    }
    for group in stems.values().filter(|g| g.len() > 1) {
        ids.extend(group.iter().copied());
    }
    let mut ids: Vec<i64> = ids.into_iter().collect();
    ids.sort_unstable();
    ids
}

fn load_embeddings(conn: &Connection, ids: &[i64]) -> Result<HashMap<i64, Vec<f32>>> {
    let mut out = HashMap::new();
    let mut statement = conn.prepare_cached("SELECT embedding FROM clip_embeddings WHERE file_id=?1")?;
    for id in ids {
        if let Some(blob) = statement.query_row([id], |r| r.get::<_, Vec<u8>>(0)).optional()?
            && let Some(vector) = ndg::decode_embedding(&blob) {
                out.insert(*id, vector);
            }
    }
    Ok(out)
}

/// A RAW and its JPEG are one try; the viewable (non-RAW) file is primary.
pub fn shots(items: &[&Item]) -> Vec<CatalogTakeShot> {
    let mut order: Vec<String> = Vec::new();
    let mut by_stem: HashMap<String, Vec<&Item>> = HashMap::new();
    for item in items {
        let stem = ndg::stem(&item.path);
        if !by_stem.contains_key(&stem) {
            order.push(stem.clone());
        }
        by_stem.entry(stem).or_default().push(item);
    }
    let mut shots: Vec<CatalogTakeShot> = order
        .iter()
        .filter_map(|stem| {
            let mut files = by_stem.get(stem)?.clone();
            crate::util::sort::sort_by(&mut files, |a, b| {
                ndg::is_raw(&a.path).cmp(&ndg::is_raw(&b.path)).then_with(|| a.path.cmp(&b.path)).then(a.id.cmp(&b.id))
            });
            Some(CatalogTakeShot {
                primary_file_id: files[0].id,
                file_ids: files.iter().map(|f| f.id).take(8).collect(),
                path: files[0].path.clone(),
                captured_at: files.iter().filter_map(|f| f.time).reduce(f64::min),
            })
        })
        .collect();
    crate::util::sort::sort_by(&mut shots, |a, b| {
        a.captured_at
            .unwrap_or(0.0)
            .total_cmp(&b.captured_at.unwrap_or(0.0))
            .then_with(|| a.path.cmp(&b.path))
            .then(a.primary_file_id.cmp(&b.primary_file_id))
    });
    shots
}

pub fn key(sorted_ids: &[i64]) -> String {
    let text = sorted_ids.iter().map(|id| id.to_string()).collect::<Vec<_>>().join(",");
    let digest = Sha256::digest(text.as_bytes());
    format!("takes-{}", hex::encode(&digest[..8]))
}

pub fn decide(conn: &Connection, decision: &CatalogTakeDecision) -> Result<()> {
    ensure!(
        !decision.group_key.is_empty()
            && decision.group_key.chars().count() <= 200
            && (1..=MAX_SCORED_FILES).contains(&decision.file_ids.len())
            && decision.file_ids.iter().all(|id| *id > 0)
            && ["keepAll", "skip", "reopen"].contains(&decision.decision.as_str()),
        "Invalid take decision"
    );
    if decision.decision == "reopen" {
        conn.execute("DELETE FROM take_group_decisions WHERE group_key=?1", [&decision.group_key])?;
        let ids: HashSet<i64> = decision.file_ids.iter().copied().collect();
        let mut statement = conn.prepare("SELECT group_key,file_ids_json FROM take_group_decisions")?;
        let stored: Vec<(String, String)> =
            statement.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<fileid_sqlite::Result<_>>()?;
        for (key, json) in stored {
            if fileid_json::from_str::<Vec<i64>>(&json).is_ok_and(|s| ids.is_subset(&s.into_iter().collect())) {
                conn.execute("DELETE FROM take_group_decisions WHERE group_key=?1", [key])?;
            }
        }
        return Ok(());
    }
    let mut ids: Vec<i64> = decision.file_ids.iter().copied().collect::<HashSet<_>>().into_iter().collect();
    ids.sort_unstable();
    conn.execute(
        "INSERT INTO take_group_decisions(group_key,decision,file_ids_json,decided_at) VALUES(?1,?2,?3,?4)
         ON CONFLICT(group_key) DO UPDATE SET decision=excluded.decision,file_ids_json=excluded.file_ids_json,decided_at=excluded.decided_at",
        params![decision.group_key, decision.decision, fileid_json::to_string(&ids)?, now()],
    )?;
    Ok(())
}

pub fn goal_unavailable(goal: &str, order: &[i64]) -> CatalogTakeGoalRanking {
    CatalogTakeGoalRanking {
        goal: goal.into(),
        status: "unavailable".into(),
        order: order.to_vec(),
        met_file_ids: vec![],
        summary: "Ranking by a goal isn't available on this computer yet. The order stays on photo quality.".into(),
        model: None,
    }
}

fn now() -> f64 {
    crate::util::civil_time::Timestamp::now().unix_millis() as f64 / 1000.0
}

pub struct ScoreJob {
    shots: Vec<CatalogTakeShot>,
    rows: HashMap<i64, FileRow>,
    cached: HashMap<i64, Signals>,
    version: String,
}

struct FileRow {
    path: String,
    kind: String,
    revision: String,
}

/// Behind a trait so the shared face-quality gate can replace this judgement without touching the scorer. `None` means
/// the detector could not run: used once, not cached.
pub trait TakeFaceAnalyzer {
    fn id(&self) -> &str;
    fn faces(&mut self, rgb: &[u8], width: u32, height: u32, detail: Option<&mut Detail>) -> Option<Vec<Face>>;
    fn analyze(&mut self, rgb: &[u8], width: u32, height: u32, detail: Option<&mut Detail>) -> Option<(Vec<Face>, Option<Vec<Box2>>)> {
        self.faces(rgb, width, height, detail).map(|faces| (faces, None))
    }
    /// False when no detector is installed, so wide frames are not tiled for nothing.
    fn detects(&self) -> bool {
        true
    }
    /// Cropped as decoded. `None` when the analyzer could not run.
    #[cfg(all(target_os = "macos", feature = "apple-adapters"))]
    fn tile_faces(&mut self, _tiles: &crate::apple::faces::TakeTiles, _tile: &take_scoring::Tile) -> Option<Vec<Face>> {
        None
    }
}

/// Face Mesh reads each face from the full decode at the tile size (at 1024 px its closed-eye precision falls from ~0.7
/// to 0.5); only a square around the face is resized, costing a few ms where resizing a 33 MP frame to 2048 px took
/// 226–275 ms.
pub struct Detail<'a> {
    source: &'a [u8],
    width: u32,
    height: u32,
    deferred: Option<Deferred<'a>>,
}

type Decoded = (Vec<u8>, u32, u32);

struct Deferred<'a> {
    load: Box<dyn FnMut() -> Option<Decoded> + 'a>,
    loaded: std::cell::OnceCell<Option<Decoded>>,
}

impl<'a> Detail<'a> {
    pub fn new(source: &'a [u8], width: u32, height: u32) -> Self {
        Self { source, width, height, deferred: None }
    }

    pub fn deferred(load: impl FnMut() -> Option<Decoded> + 'a) -> Self {
        Self { source: &[], width: 0, height: 0, deferred: Some(Deferred { load: Box::new(load), loaded: std::cell::OnceCell::new() }) }
    }

    pub fn load(&mut self) -> Option<(&[u8], u32, u32)> {
        match self.deferred.as_mut() {
            None => Some((self.source, self.width, self.height)),
            Some(Deferred { load, loaded }) => loaded.get_or_init(|| load()).as_ref().map(|(rgb, w, h)| (rgb.as_slice(), *w, *h)),
        }
    }

    #[cfg(test)]
    pub fn into_loaded(self) -> Option<Decoded> {
        self.deferred.and_then(|deferred| deferred.loaded.into_inner().flatten())
    }

    pub fn face(&self, face: &Detection, width: u32, height: u32) -> Option<(Vec<u8>, u32, u32, Detection)> {
        let (sx, sy) = (self.width as f32 / width as f32, self.height as f32 / height as f32);
        let to_source = scaled(face, sx, sy);
        let [x1, y1, x2, y2] = to_source.bbox;
        let half = (x2 - x1).max(y2 - y1) * 1.5;
        let (cx, cy) = ((x1 + x2) * 0.5, (y1 + y2) * 0.5);
        let left = ((cx - half).floor().max(0.0) as u32).min(self.width - 1);
        let top = ((cy - half).floor().max(0.0) as u32).min(self.height - 1);
        let right = ((cx + half).ceil().max(0.0) as u32).clamp(left + 1, self.width);
        let bottom = ((cy + half).ceil().max(0.0) as u32).clamp(top + 1, self.height);
        let tile = take_scoring::Tile { x: left as usize, y: top as usize, width: (right - left) as usize, height: (bottom - top) as usize };
        let region = crop_rgb(self.source, self.width as usize, &tile);
        let scale = (take_scoring::TILE_LONG_SIDE as f32 / self.width.max(self.height) as f32).min(1.0);
        let (rw, rh) = (((tile.width as f32 * scale).round() as u32).max(1), ((tile.height as f32 * scale).round() as u32).max(1));
        let pixels = if (rw as usize, rh as usize) == (tile.width, tile.height) {
            region
        } else {
            crate::pipeline::decode::resize_rgb_quality(&region, tile.width, tile.height, rw as usize, rh as usize)
        };
        let local = Detection {
            bbox: [(x1 - left as f32) * scale, (y1 - top as f32) * scale, (x2 - left as f32) * scale, (y2 - top as f32) * scale],
            landmarks: to_source.landmarks.map(|[x, y]| [(x - left as f32) * scale, (y - top as f32) * scale]),
            score: face.score,
        };
        Some((pixels, rw, rh, local))
    }
}

pub struct YuNetFaces {
    model: Option<crate::models::yunet::YuNet>,
    mesh: Option<crate::models::face_mesh::FaceMesh>,
}

impl YuNetFaces {
    pub fn load() -> Self {
        let model = crate::models::yunet::default_weights_path()
            .ok()
            .filter(|path| path.exists())
            .and_then(|path| crate::models::yunet::YuNet::load(path).ok());
        let mesh = model
            .as_ref()
            .and_then(|_| crate::models::face_mesh::default_weights_path().ok())
            .filter(|path| path.exists())
            .and_then(|path| crate::models::face_mesh::FaceMesh::load(path).ok());
        Self { model, mesh }
    }
}

#[cfg(not(all(target_os = "macos", feature = "apple-adapters")))]
static TAKE_FACES: crate::models::idle::IdleSlot<YuNetFaces> =
    crate::models::idle::IdleSlot::new("take faces", crate::models::idle::PARK_AFTER);

#[cfg(not(all(target_os = "macos", feature = "apple-adapters")))]
impl YuNetFaces {
    /// Models stay loaded between requests and park when idle; nothing is kept while the detector is not installed, so
    /// installing it takes effect on the next request.
    pub fn with_loaded<R>(work: impl FnOnce(&mut Self) -> R) -> R {
        let mut work = Some(work);
        if !crate::coordinator::process_gpu_device_removed() {
            let held = TAKE_FACES.with(
                || {
                    let loaded = Self::load();
                    ensure!(loaded.model.is_some(), "face detector not installed");
                    Ok(loaded)
                },
                |faces| {
                    if faces.mesh.is_none() {
                        faces.mesh = crate::models::face_mesh::default_weights_path()
                            .ok()
                            .filter(|path| path.exists())
                            .and_then(|path| crate::models::face_mesh::FaceMesh::load(path).ok());
                    }
                    work.take().map(|work| work(faces))
                },
            );
            if let Ok(Some(result)) = held {
                return result;
            }
        }
        let mut fresh = Self::load();
        (work.take().expect("not run by the held models"))(&mut fresh)
    }
}

impl TakeFaceAnalyzer for YuNetFaces {
    fn id(&self) -> &str {
        match (&self.model, &self.mesh) {
            (Some(_), Some(_)) => "yunet-mesh-v2",
            (Some(_), None) => "yunet-v1",
            _ => "no-faces-v1",
        }
    }

    fn detects(&self) -> bool {
        self.model.is_some()
    }

    fn faces(&mut self, rgb: &[u8], width: u32, height: u32, detail: Option<&mut Detail>) -> Option<Vec<Face>> {
        let Some(model) = self.model.as_mut() else { return Some(vec![]) };
        let found = model.detect(rgb, width, height).ok()?;
        let (w, h) = (width as f64, height as f64);
        let mut faces = Vec::new();
        for d in found.into_iter().take(16) {
            let [x1, y1, x2, y2] = d.bbox;
            let eyes_open = match self.mesh.as_mut() {
                Some(mesh) if f64::from((x2 - x1).min(y2 - y1)) >= take_scoring::MIN_FACE_PIXELS => {
                    let open = match detail.as_deref().and_then(|detail| detail.face(&d, width, height)) {
                        Some((pixels, pw, ph, local)) => mesh.eyes_open(&pixels, pw, ph, &local),
                        None => mesh.eyes_open(rgb, width, height, &d),
                    };
                    open.ok()?.map(take_scoring::round4)
                }
                _ => None,
            };
            let x = (x1 as f64 / w).clamp(0.0, 1.0);
            let y = (y1 as f64 / h).clamp(0.0, 1.0);
            faces.push(Face {
                x: take_scoring::round4(x),
                y: take_scoring::round4(y),
                width: take_scoring::round4(((x2 - x1) as f64 / w).clamp(0.0, 1.0 - x)),
                height: take_scoring::round4(((y2 - y1) as f64 / h).clamp(0.0, 1.0 - y)),
                quality: Some(take_scoring::round4(d.score as f64)),
                eyes_open,
            });
        }
        Some(faces)
    }
}

fn scaled(d: &Detection, sx: f32, sy: f32) -> Detection {
    let [x1, y1, x2, y2] = d.bbox;
    Detection {
        bbox: [x1 * sx, y1 * sy, x2 * sx, y2 * sy],
        landmarks: d.landmarks.map(|[x, y]| [x * sx, y * sy]),
        score: d.score,
    }
}

/// The caller scores without holding the database lock.
pub fn prepare(conn: &Connection, file_ids: &[i64], faces_id: &str) -> Result<ScoreJob> {
    ensure!(
        (1..=MAX_SCORED_FILES).contains(&file_ids.len()) && file_ids.iter().all(|id| *id > 0),
        "Invalid take selection"
    );
    let version = format!("{}/{}", take_scoring::VERSION, faces_id);
    let mut ids: Vec<i64> = file_ids.iter().copied().collect::<HashSet<_>>().into_iter().collect();
    ids.sort_unstable();
    let mut items = Vec::new();
    let mut rows = HashMap::new();
    let mut cached = HashMap::new();
    let mut statement = conn.prepare_cached(
        "SELECT f.path_text,f.kind,f.created_at,q.signals_json,q.source_revision,q.version
         FROM files f LEFT JOIN take_quality q ON q.file_id=f.id WHERE f.id=?1 AND f.kind IN ('image','video')",
    )?;
    for id in ids {
        let Some((path, kind, time, json, stored_revision, stored_version)) = statement
            .query_row([id], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, Option<f64>>(2)?,
                    r.get::<_, Option<String>>(3)?,
                    r.get::<_, Option<String>>(4)?,
                    r.get::<_, Option<String>>(5)?,
                ))
            })
            .optional()?
        else {
            continue;
        };
        let revision = super::timeline::revision(conn, id)?;
        if stored_revision.as_deref() == Some(revision.as_str()) && stored_version.as_deref() == Some(version.as_str())
            && let Some(signals) = json.and_then(|j| fileid_json::from_str::<Signals>(&j).ok()) {
                cached.insert(id, signals);
            }
        items.push(Item { id, path: path.clone(), time, phash: None, embedding: None });
        rows.insert(id, FileRow { path, kind, revision });
    }
    ensure!(!items.is_empty(), "None of these files can be scored");
    let refs: Vec<&Item> = items.iter().collect();
    Ok(ScoreJob { shots: shots(&refs), rows, cached, version })
}

pub struct Scored {
    pub qualities: Vec<CatalogTakeQuality>,
    fresh: Vec<(i64, String, String)>,
    version: String,
}

pub fn compute(job: ScoreJob, faces: &mut dyn TakeFaceAnalyzer) -> Scored {
    let measured = missing(&job).into_iter().map(|(id, row)| (id, measure(row, faces))).collect();
    finish(job, measured)
}

/// One analyzer per worker, a photo each at a time.
pub fn compute_with<A: TakeFaceAnalyzer + Send>(job: ScoreJob, analyzers: &mut [A]) -> Scored {
    let queue = crate::util::sync::Mutex::new(missing(&job));
    let measured = crate::util::sync::Mutex::new(Vec::new());
    std::thread::scope(|scope| {
        for faces in analyzers.iter_mut() {
            let (queue, measured) = (&queue, &measured);
            // User-initiated QoS: Vision schedules by the caller's QoS.
            scope.spawn(move || {
                crate::util::qos::interactive(|| loop {
                    // Bound first: a guard in the `while let` scrutinee would be held through the body and serialise
                    // the workers.
                    let next = queue.lock().pop();
                    let Some((id, row)) = next else { break };
                    let value = measure(row, faces);
                    measured.lock().push((id, value));
                });
            });
        }
    });
    finish(job, measured.into_inner())
}

fn missing(job: &ScoreJob) -> Vec<(i64, &FileRow)> {
    let mut rows: Vec<(i64, &FileRow)> = job
        .shots
        .iter()
        .filter(|shot| !job.cached.contains_key(&shot.primary_file_id))
        .filter_map(|shot| job.rows.get(&shot.primary_file_id).map(|row| (shot.primary_file_id, row)))
        .collect();
    rows.reverse();
    rows
}

fn measure(row: &FileRow, faces: &mut dyn TakeFaceAnalyzer) -> Option<(Signals, bool)> {
    if row.kind == "video" {
        video_signals(Path::new(&row.path)).map(|s| (s, true))
    } else {
        photo_signals(Path::new(&row.path), faces)
    }
}

fn finish(job: ScoreJob, mut measured: Vec<(i64, Option<(Signals, bool)>)>) -> Scored {
    measured.sort_by_key(|(id, _)| *id);
    let mut signals: HashMap<i64, Signals> = job.cached;
    let mut fresh = Vec::new();
    for (id, value) in measured {
        let Some((value, complete)) = value else { continue };
        if complete
            && let Some(row) = job.rows.get(&id)
            && let Ok(json) = fileid_json::to_string(&value)
        {
            fresh.push((id, row.revision.clone(), json));
        }
        signals.insert(id, value);
    }
    let scored = take_scoring::score(
        &job.shots
            .iter()
            .map(|s| Shot {
                primary_file_id: s.primary_file_id,
                file_ids: s.file_ids.clone(),
                path: s.path.clone(),
                signals: signals.get(&s.primary_file_id).cloned(),
            })
            .collect::<Vec<_>>(),
    );
    Scored { qualities: scored.into_iter().map(quality).collect(), fresh, version: job.version }
}

pub fn store(conn: &Connection, scored: &Scored) -> Result<()> {
    let at = now();
    for (id, revision, json) in &scored.fresh {
        conn.execute(
            "INSERT INTO take_quality(file_id,source_revision,version,signals_json,computed_at) VALUES(?1,?2,?3,?4,?5)
             ON CONFLICT(file_id) DO UPDATE SET source_revision=excluded.source_revision,version=excluded.version,
               signals_json=excluded.signals_json,computed_at=excluded.computed_at",
            params![id, revision, scored.version, json, at],
        )?;
    }
    Ok(())
}

fn photo_signals(path: &Path, faces: &mut dyn TakeFaceAnalyzer) -> Option<(Signals, bool)> {
    #[cfg(all(target_os = "macos", feature = "apple-adapters"))]
    {
        crate::apple::faces::take_image_signals(path, faces)
    }
    #[cfg(not(all(target_os = "macos", feature = "apple-adapters")))]
    {
        image_signals(path, faces)
    }
}

/// `None` when the analyzer could not run (used once, not cached).
pub(crate) fn first_pass(
    faces: &mut dyn TakeFaceAnalyzer,
    rgb: &[u8],
    width: u32,
    height: u32,
    detail: Option<&mut Detail>,
) -> Option<(Vec<Face>, Option<Vec<Box2>>)> {
    faces.analyze(rgb, width, height, detail)
}

pub(crate) fn tiled_faces(faces: &mut dyn TakeFaceAnalyzer, wide: &[u8], ww: u32, wh: u32) -> Option<Vec<Face>> {
    let mut tiled = Vec::new();
    for tile in take_scoring::tiles(ww as usize, wh as usize) {
        let crop = crop_rgb(wide, ww as usize, &tile);
        let found_in_tile = faces.faces(&crop, tile.width as u32, tile.height as u32, None)?;
        tiled.extend(found_in_tile.iter().map(|face| take_scoring::placing(face, &tile, ww as usize, wh as usize)));
    }
    Some(tiled)
}

#[cfg_attr(all(target_os = "macos", feature = "apple-adapters"), allow(dead_code))]
fn image_signals(path: &Path, faces: &mut dyn TakeFaceAnalyzer) -> Option<(Signals, bool)> {
    let (source, sw, sh) = crate::pipeline::decode::decode_image_sync(path, None).ok()?;
    let (rgb, w, h) = fit_from(&source, sw, sh, take_scoring::ANALYSIS_LONG_SIDE);
    let luma = Luma::from_rgb(&rgb, w as usize, h as usize);
    let mut detail = (sw.max(sh) > take_scoring::ANALYSIS_LONG_SIDE).then(|| Detail::new(&source, sw, sh));
    let Some((found, people)) = first_pass(faces, &rgb, w, h, detail.as_mut()) else {
        return Some((take_scoring::signals(&luma, vec![], None::<Vec<Box2>>), false));
    };
    if !faces.detects() || !take_scoring::wants_tiles(sw.max(sh), w as usize, h as usize, &found, people.as_deref()) {
        return Some((take_scoring::signals(&luma, found, people), true));
    }
    let (wide, ww, wh) = fit_from(&source, sw, sh, take_scoring::TILE_LONG_SIDE);
    drop(detail);
    drop(source);
    let Some(tiled) = tiled_faces(faces, &wide, ww, wh) else {
        return Some((take_scoring::signals(&luma, found, people), false));
    };
    let merged = take_scoring::merge_faces(&found, &tiled);
    Some((take_scoring::signals_at(&luma, merged, people, Some(ww.max(wh) as usize)), true))
}

fn fit_from(rgb: &[u8], w: u32, h: u32, long_side: u32) -> (Vec<u8>, u32, u32) {
    if w.max(h) <= long_side || w == 0 || h == 0 {
        return (rgb.to_vec(), w, h);
    }
    let scale = long_side as f64 / w.max(h) as f64;
    let (nw, nh) = (((w as f64 * scale).round() as u32).max(1), ((h as f64 * scale).round() as u32).max(1));
    (crate::pipeline::decode::resize_rgb_quality(rgb, w as usize, h as usize, nw as usize, nh as usize), nw, nh)
}

pub(crate) fn crop_rgb(rgb: &[u8], width: usize, tile: &take_scoring::Tile) -> Vec<u8> {
    let mut out = Vec::with_capacity(tile.width * tile.height * 3);
    for row in tile.y..tile.y + tile.height {
        let start = (row * width + tile.x) * 3;
        out.extend_from_slice(&rgb[start..start + tile.width * 3]);
    }
    out
}

fn video_signals(path: &Path) -> Option<Signals> {
    use std::sync::atomic::AtomicBool;
    let cancelled = AtomicBool::new(false);
    let probe = super::timeline_media::probe(path, &cancelled).ok()?;
    let (w, h) = super::video_export::fitted_size(probe.width, probe.height, take_scoring::VIDEO_LONG_SIDE);
    let frame = |seconds: f64| {
        take_frame(path, seconds, (w, h), &cancelled).map(|rgb| Luma::from_rgb(&rgb, w as usize, h as usize))
    };
    let pairs: Vec<(f64, Luma, Luma)> = take_scoring::anchor_times(probe.duration, 6, 0.2)
        .into_iter()
        .filter_map(|t| Some((t, frame(t)?, frame(t + 0.2)?)))
        .collect();
    take_scoring::video_signals(&pairs, probe.duration)
}

/// The Mac app's engine has no FFmpeg runtime; it takes frames from AVFoundation.
#[cfg(all(target_os = "macos", feature = "apple-adapters"))]
fn take_frame(path: &Path, seconds: f64, size: (u32, u32), cancelled: &std::sync::atomic::AtomicBool) -> Option<Vec<u8>> {
    let output = std::env::temp_dir().join(format!("fileid-take-frame-{}.jpg", crate::util::uuid::Uuid::new_v4()));
    let decoded = super::timeline_media::frame_jpeg(path, seconds, size, &output, cancelled)
        .ok()
        .and_then(|()| fileid_image::open(&output, &fileid_image::Limits::default()).ok());
    let _ = std::fs::remove_file(&output);
    let img = decoded?;
    (img.dimensions() == size).then(|| img.into_rgb())
}

#[cfg(not(all(target_os = "macos", feature = "apple-adapters")))]
fn take_frame(path: &Path, seconds: f64, size: (u32, u32), cancelled: &std::sync::atomic::AtomicBool) -> Option<Vec<u8>> {
    super::video_export::frame_rgb(path, seconds, size.0, size.1, cancelled).ok()
}

fn quality(q: take_scoring::Quality) -> CatalogTakeQuality {
    let read = q.sharpness.is_some();
    let to_box = |b: Box2| CatalogTakeBox { x: b.x, y: b.y, width: b.width, height: b.height };
    CatalogTakeQuality {
        primary_file_id: q.primary_file_id,
        file_ids: q.file_ids,
        path: q.path,
        score: q.score,
        rank: q.rank,
        recommended: q.recommended,
        reasons: q.reasons,
        sharpness: q.sharpness,
        exposure: q.exposure,
        motion_blur: read.then_some(q.motion_blur),
        face_count: read.then_some(q.face_count),
        eyes_closed: read.then_some(q.eyes_closed),
        face_cut_off: read.then_some(q.face_cut_off),
        stability: q.stability,
        action: q.action,
        peak_seconds: q.peak_seconds,
        subject: q.subject.map(to_box),
        faces: q
            .faces
            .iter()
            .take(16)
            .map(|f| CatalogTakeBox { x: f.x, y: f.y, width: f.width, height: f.height })
            .collect(),
    }
}

#[cfg(test)]
mod tests {
    #[cfg(all(target_os = "macos", feature = "apple-adapters"))]
    #[test]
    fn a_video_is_scored_from_avfoundation_frames() {
        let clip = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../../../shared/test-corpus/conformance-media/clip-rotated.mov");
        if !crate::models::native_process::self_worker::test_worker_present() {
            eprintln!("skipped: frames come from a worker process and no engine binary is built (set FILEID_TEST_ENGINE_PATH)");
            return;
        }
        assert!(super::video_signals(&clip).is_some(), "the Mac engine has no FFmpeg runtime; frames come from AVFoundation");
    }

    use super::*;

    struct Scripted {
        calls: Vec<(u32, u32)>,
        detects: bool,
        detail: Vec<Option<(u32, u32)>>,
    }

    impl TakeFaceAnalyzer for Scripted {
        fn id(&self) -> &'static str {
            "scripted"
        }
        fn detects(&self) -> bool {
            self.detects
        }
        fn faces(&mut self, _: &[u8], width: u32, height: u32, detail: Option<&mut Detail>) -> Option<Vec<Face>> {
            self.calls.push((width, height));
            self.detail.push(detail.map(|d| (d.width, d.height)));
            let face = Face { x: 0.45, y: 0.45, width: 0.1, height: 0.1, quality: Some(0.5), eyes_open: Some(0.9) };
            Some(if self.calls.len() == 1 { vec![] } else { vec![face] })
        }
    }

    #[test]
    fn a_wide_frame_without_faces_is_tiled_and_judged_at_the_tile_scale() {
        let directory = std::env::temp_dir().join(format!("fileid-take-tiles-{}", crate::util::uuid::Uuid::new_v4()));
        std::fs::create_dir(&directory).unwrap();
        let path = directory.join("wide.png");
        fileid_image::Image::from_fn(4096, 2048, fileid_image::Layout::Rgb, |x, y| {
            [(x % 251) as u8, (y % 241) as u8, 128, 255]
        })
        .save(&path)
        .unwrap();
        let mut faces = Scripted { calls: vec![], detects: true, detail: vec![] };
        let (signals, complete) = image_signals(&path, &mut faces).unwrap();
        assert!(complete);
        assert_eq!(faces.calls[0], (1024, 512));
        assert_eq!(faces.calls.len(), 1 + take_scoring::TILE_GRID * take_scoring::TILE_GRID);
        assert_eq!(faces.detail[0], Some((4096, 2048)), "the mesh reads the full decode");
        assert!(faces.detail[1..].iter().all(Option::is_none), "tiles are already at that size");
        assert_eq!(signals.face_long_side, Some(2048));
        assert_eq!(signals.faces.len(), 4);
        let mut idle = Scripted { calls: vec![], detects: false, detail: vec![] };
        let (plain, _) = image_signals(&path, &mut idle).unwrap();
        assert_eq!(idle.calls.len(), 1);
        assert_eq!(plain.face_long_side, None);
        let _ = std::fs::remove_dir_all(&directory);
    }

    #[test]
    fn face_regions_match_the_photo_resized_to_the_tile_size() {
        let (w, h) = (4096u32, 2048u32);
        let source: Vec<u8> = (0..w * h).flat_map(|i| [((i % w) / 16) as u8, ((i / w) / 8) as u8, ((i % w + i / w) % 256) as u8]).collect();
        let detail = Detail::new(&source, w, h);
        let face = Detection { bbox: [400.0, 200.0, 440.0, 250.0], landmarks: [[410.0, 215.0], [430.0, 215.0], [420.0, 230.0], [0.0; 2], [0.0; 2]], score: 0.9 };
        let (pixels, pw, ph, local) = detail.face(&face, 1024, 512).unwrap();
        assert_eq!(pixels.len(), (pw * ph * 3) as usize);
        let side = 2.0 * 50.0 * 4.0 * 1.5 / 2.0;
        assert!((pw as f32 - side).abs() <= 2.0 && (ph as f32 - side).abs() <= 2.0, "{pw}x{ph}");
        assert!((local.bbox[2] - local.bbox[0] - 80.0).abs() < 1e-3 && (local.bbox[3] - local.bbox[1] - 100.0).abs() < 1e-3);
        let (whole, ww, _) = fit_from(&source, w, h, take_scoring::TILE_LONG_SIDE);
        let (gx, gy) = ((local.landmarks[2][0]) as usize, (local.landmarks[2][1]) as usize);
        let (fx, fy) = ((face.landmarks[2][0] * 2.0) as usize, (face.landmarks[2][1] * 2.0) as usize);
        for c in 0..3 {
            let a = i32::from(pixels[(gy * pw as usize + gx) * 3 + c]);
            let b = i32::from(whole[(fy * ww as usize + fx) * 3 + c]);
            assert!((a - b).abs() <= 2, "channel {c}: {a} vs {b}");
        }
        let edge = Detection { bbox: [0.0, 0.0, 30.0, 30.0], ..face };
        let (_, ew, eh, _) = detail.face(&edge, 1024, 512).unwrap();
        assert!(ew > 0 && eh > 0);
    }

    #[test]
    fn crops_copy_the_tile_rows() {
        let rgb: Vec<u8> = (0..4 * 3 * 3).map(|v| v as u8).collect();
        let tile = take_scoring::Tile { x: 1, y: 1, width: 2, height: 2 };
        assert_eq!(crop_rgb(&rgb, 4, &tile), vec![15, 16, 17, 18, 19, 20, 27, 28, 29, 30, 31, 32]);
    }

    fn blob(first: f32, second: f32) -> Vec<u8> {
        let mut vector = vec![0.0_f32; 512];
        vector[0] = first;
        vector[1] = second;
        vector.into_iter().flat_map(f32::to_le_bytes).collect()
    }

    fn insert(conn: &Connection, id: i64, path: &str, time: f64, angle: f32) {
        conn.execute(
            "INSERT INTO files(id,path_text,path_hash,size_bytes,created_at,modified_at,scanned_at,kind,extension) VALUES(?1,?2,?1,100,?3,?3,0,'image','jpg')",
            params![id, path, time],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO clip_embeddings(file_id,embedding,model) VALUES(?1,?2,'mobileclip_s2')",
            params![id, blob(angle.cos(), angle.sin())],
        )
        .unwrap();
    }

    #[test]
    fn derived_files_and_event_members_are_left_out_of_suggestions() {
        let conn = crate::db::test_support::memory_db();
        for (id, name, time) in [(1, "A1", 100.0), (2, "A2", 101.0), (11, "B1", 9000.0), (12, "B2", 9001.0), (21, "C1", 20000.0), (22, "C2", 20001.0)] {
            insert(&conn, id, &format!("/c/{name}.JPG"), time, 0.0);
        }
        conn.execute("INSERT INTO catalog_events(id,title) VALUES('e','Event')", []).unwrap();
        conn.execute("INSERT INTO catalog_event_files(event_id,file_id) VALUES('e',11)", []).unwrap();
        conn.execute("INSERT INTO catalog_assets(original_id,derived_id,role,recipe_json) VALUES(1,22,'export','{}')", []).unwrap();
        let groups = discover(&conn, 0, 100).unwrap();
        assert_eq!(groups.len(), 1);
        assert_eq!(groups[0].file_ids(), vec![1, 2]);
        let plan: Vec<String> = conn
            .prepare("EXPLAIN QUERY PLAN SELECT f.id FROM files f WHERE f.id NOT IN (SELECT derived_id FROM catalog_assets) AND f.id NOT IN (SELECT file_id FROM catalog_event_files)")
            .unwrap()
            .query_map([], |row| row.get::<_, String>(3))
            .unwrap()
            .collect::<fileid_sqlite::Result<_>>()
            .unwrap();
        assert!(plan.iter().all(|line| !line.contains("CORRELATED")), "{plan:?}");
    }

    fn insert_content(conn: &Connection, id: i64, path: &str, time: f64, angle: f32, hash: u8, size: i64) {
        conn.execute(
            "INSERT INTO files(id,path_text,path_hash,size_bytes,created_at,modified_at,scanned_at,kind,extension,content_hash) VALUES(?1,?2,?1,?5,?3,?3,0,'image','jpg',?4)",
            params![id, path, time, vec![hash; 32], size],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO clip_embeddings(file_id,embedding,model) VALUES(?1,?2,'mobileclip_s2')",
            params![id, blob(angle.cos(), angle.sin())],
        )
        .unwrap();
    }

    #[test]
    fn byte_identical_copies_are_not_takes() {
        let conn = crate::db::test_support::memory_db();
        insert_content(&conn, 1, "/c/dup b.jpg", 100.0, 0.0, 7, 5000);
        insert_content(&conn, 2, "/c/dup b again.jpg", 101.0, 0.0, 7, 5000);
        assert!(discover(&conn, 0, 100).unwrap().is_empty());
    }

    #[test]
    fn a_group_of_three_with_two_copies_shows_two_tries_and_keeps_the_lowest_id() {
        let conn = crate::db::test_support::memory_db();
        insert_content(&conn, 5, "/c/one.jpg", 100.0, 0.0, 7, 5000);
        insert_content(&conn, 2, "/c/one copy.jpg", 99.0, 0.0, 7, 5000);
        insert_content(&conn, 3, "/c/other.jpg", 101.0, 0.05, 8, 5000);
        let groups = discover(&conn, 0, 100).unwrap();
        assert_eq!(groups.len(), 1);
        assert_eq!(groups[0].file_ids(), vec![2, 3]);
        assert_eq!(groups[0].shots.len(), 2);
    }

    #[test]
    fn files_too_large_for_a_full_hash_and_files_without_a_hash_are_never_collapsed() {
        let conn = crate::db::test_support::memory_db();
        insert_content(&conn, 1, "/c/a.jpg", 100.0, 0.0, 7, 17 * 1024 * 1024);
        insert_content(&conn, 2, "/c/b.jpg", 101.0, 0.0, 7, 17 * 1024 * 1024);
        assert_eq!(discover(&conn, 0, 100).unwrap().len(), 1);
        insert(&conn, 3, "/c/c.jpg", 5000.0, 0.0);
        insert(&conn, 4, "/c/d.jpg", 5001.0, 0.0);
        assert_eq!(discover(&conn, 0, 100).unwrap().len(), 2);
    }

    #[test]
    fn pages_continue_the_ranked_list_where_the_last_one_stopped() {
        let conn = crate::db::test_support::memory_db();
        for (id, time) in [(1, 100.0), (2, 101.0), (3, 5000.0), (4, 5001.0), (5, 9000.0), (6, 9001.0)] {
            insert(&conn, id, &format!("/c/{id}.JPG"), time, 0.0);
        }
        let keys = |offset, limit| -> Vec<String> {
            discover(&conn, offset, limit).unwrap().into_iter().map(|g| g.group_key).collect()
        };
        let all = keys(0, 100);
        assert_eq!(all.len(), 3);
        assert_eq!(keys(0, 2), all[..2]);
        assert_eq!(keys(2, 2), all[2..]);
        assert!(keys(3, 2).is_empty());
    }

    #[test]
    fn page_bounds_default_to_one_full_page_and_refuse_nonsense() {
        assert_eq!(page_bounds(None, None).unwrap(), (0, MAX_PAGE));
        assert_eq!(page_bounds(Some(300), Some(50)).unwrap(), (300, 50));
        assert!(page_bounds(Some(-1), None).is_err());
        assert!(page_bounds(None, Some(0)).is_err());
        assert!(page_bounds(None, Some(MAX_PAGE + 1)).is_err());
    }

    #[test]
    fn bursts_group_into_shots_with_raw_twins_and_choices_hide_them() {
        let conn = crate::db::test_support::memory_db();
        insert(&conn, 1, "/c/JPEGs/DSC1.JPG", 100.0, 0.0);
        insert(&conn, 2, "/c/RAWs/DSC1.ARW", 100.0, 0.0);
        insert(&conn, 3, "/c/JPEGs/DSC2.JPG", 102.0, 0.05);
        insert(&conn, 4, "/c/RAWs/DSC2.ARW", 102.0, 0.05);
        insert(&conn, 5, "/c/JPEGs/DSC3.JPG", 103.0, 1.2);
        insert(&conn, 6, "/c/JPEGs/DSC9.JPG", 5000.0, 0.0);
        insert(&conn, 7, "/c/JPEGs/DSC10.JPG", 5001.0, 0.02);
        let groups = discover(&conn, 0, 100).unwrap();
        assert_eq!(groups.len(), 2);
        let burst = groups.iter().find(|g| g.shots.len() == 2 && g.shots[0].primary_file_id == 1).unwrap();
        assert_eq!(burst.shots[0].file_ids, vec![1, 2]);
        assert_eq!(burst.shots[1].file_ids, vec![3, 4]);
        assert_eq!(burst.kind, "photos");
        assert!(groups.iter().all(|g| g.group_key.starts_with("takes-")));
        assert_eq!(groups[0].shots[0].primary_file_id, 6, "the newer group of equal size ranks first");

        let decision = |d: &str, ids: Vec<i64>| CatalogTakeDecision { group_key: burst.group_key.clone(), decision: d.into(), file_ids: ids };
        decide(&conn, &decision("skip", burst.file_ids())).unwrap();
        let groups = discover(&conn, 0, 100).unwrap();
        assert_eq!(groups.last().unwrap().status, "skipped");
        decide(&conn, &decision("keepAll", burst.file_ids())).unwrap();
        assert_eq!(discover(&conn, 0, 100).unwrap().len(), 1);
        decide(&conn, &decision("reopen", burst.file_ids())).unwrap();
        assert_eq!(discover(&conn, 0, 100).unwrap().len(), 2);
        assert!(decide(&conn, &decision("delete", burst.file_ids())).is_err());
    }

    #[test]
    fn scoring_reads_png_tries_and_caches_by_revision() {
        let dir = std::env::temp_dir().join(format!("fileid-takes-{}", crate::util::uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let conn = crate::db::test_support::memory_db();
        for (id, blur) in [(1i64, 0usize), (2, 3)] {
            let (w, h) = (96u32, 64u32);
            let mut pixels = vec![0u8; (w * h) as usize];
            for y in 0..h {
                for x in 0..w {
                    pixels[(y * w + x) as usize] = if ((x / 4) + (y / 4)) % 2 == 0 { 40 } else { 200 };
                }
            }
            if blur > 0 {
                let r = blur as isize;
                let mut blurred = vec![0u8; pixels.len()];
                for _ in 0..2 {
                    for y in 0..h as isize {
                        for x in 0..w as isize {
                            let mut sum = 0u32;
                            let mut count = 0u32;
                            for dy in -r..=r {
                                for dx in -r..=r {
                                    let xx = (x + dx).clamp(0, w as isize - 1) as usize;
                                    let yy = (y + dy).clamp(0, h as isize - 1) as usize;
                                    sum += u32::from(pixels[yy * w as usize + xx]);
                                    count += 1;
                                }
                            }
                            blurred[(y as usize) * w as usize + (x as usize)] = (sum / count) as u8;
                        }
                    }
                    pixels.copy_from_slice(&blurred);
                }
            }
            let image = fileid_image::Image::from_raw(w, h, fileid_image::Layout::Gray, pixels).unwrap();
            let path = dir.join(format!("try{id}.png"));
            image.save(&path).unwrap();
            conn.execute(
                "INSERT INTO files(id,path_text,path_hash,size_bytes,created_at,modified_at,scanned_at,kind,extension) VALUES(?1,?2,?1,100,10,10,0,'image','png')",
                params![id, path.to_string_lossy()],
            )
            .unwrap();
        }
        let mut faces = YuNetFaces { model: None, mesh: None };
        let job = prepare(&conn, &[1, 2], faces.id()).unwrap();
        let scored = compute(job, &mut faces);
        assert_eq!(scored.qualities.len(), 2);
        let best = scored.qualities.iter().find(|q| q.recommended).unwrap();
        assert_eq!(best.primary_file_id, 1);
        assert_eq!(best.reasons, vec!["Sharpest".to_string()]);
        store(&conn, &scored).unwrap();
        let job = prepare(&conn, &[1, 2], faces.id()).unwrap();
        assert_eq!(job.cached.len(), 2);
        conn.execute("UPDATE files SET size_bytes=101 WHERE id=1", []).unwrap();
        let job = prepare(&conn, &[1, 2], faces.id()).unwrap();
        assert_eq!(job.cached.len(), 1);
        std::fs::remove_dir_all(dir).ok();
    }

    #[test]
    fn a_deferred_detail_decodes_once_and_only_when_read() {
        let calls = std::cell::Cell::new(0);
        let unread = Detail::deferred(|| {
            calls.set(calls.get() + 1);
            Some((vec![0; 12], 2, 2))
        });
        assert!(unread.into_loaded().is_none());
        assert_eq!(calls.get(), 0, "never read, never decoded");
        let mut read = Detail::deferred(|| {
            calls.set(calls.get() + 1);
            Some((vec![7; 12], 2, 2))
        });
        assert_eq!(read.load().map(|(_, w, h)| (w, h)), Some((2, 2)));
        assert_eq!(read.load().map(|(rgb, _, _)| rgb[0]), Some(7));
        assert_eq!(calls.get(), 1, "decoded once");
        assert_eq!(read.into_loaded().map(|(rgb, _, _)| rgb.len()), Some(12), "kept for the tiles");
        let source = [1u8; 12];
        assert_eq!(Detail::new(&source, 2, 2).load().map(|(rgb, _, _)| rgb[0]), Some(1));
    }

    #[test]
    fn workers_measure_photos_at_the_same_time() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        use std::sync::Arc;
        struct Slow {
            running: Arc<AtomicUsize>,
            most: Arc<AtomicUsize>,
        }
        impl TakeFaceAnalyzer for Slow {
            fn id(&self) -> &'static str {
                "slow"
            }
            fn faces(&mut self, _: &[u8], _: u32, _: u32, _: Option<&mut Detail>) -> Option<Vec<Face>> {
                let now = self.running.fetch_add(1, Ordering::SeqCst) + 1;
                self.most.fetch_max(now, Ordering::SeqCst);
                std::thread::sleep(std::time::Duration::from_millis(100));
                self.running.fetch_sub(1, Ordering::SeqCst);
                Some(vec![])
            }
        }
        let dir = std::env::temp_dir().join(format!("fileid-takes-{}", crate::util::uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let conn = crate::db::test_support::memory_db();
        for id in 1i64..=4 {
            let path = dir.join(format!("shot{id}.png"));
            fileid_image::Image::from_fn(64, 48, fileid_image::Layout::Gray, |x, y| {
                [((x * 7 + y * 3 + id as u32 * 40) % 255) as u8, 0, 0, 255]
            })
            .save(&path)
            .unwrap();
            conn.execute(
                "INSERT INTO files(id,path_text,path_hash,size_bytes,created_at,modified_at,scanned_at,kind,extension) VALUES(?1,?2,?1,100,?3,?3,0,'image','png')",
                params![id, path.to_string_lossy(), id * 1000],
            )
            .unwrap();
        }
        let (running, most) = (Arc::new(AtomicUsize::new(0)), Arc::new(AtomicUsize::new(0)));
        let mut workers: Vec<Slow> = (0..2).map(|_| Slow { running: running.clone(), most: most.clone() }).collect();
        let job = prepare(&conn, &[1, 2, 3, 4], "slow").unwrap();
        let scored = compute_with(job, &mut workers);
        assert_eq!(scored.qualities.len(), 4);
        assert_eq!(scored.fresh.len(), 4);
        assert_eq!(most.load(Ordering::SeqCst), 2, "both workers measure at once");
        std::fs::remove_dir_all(dir).ok();
    }
}
