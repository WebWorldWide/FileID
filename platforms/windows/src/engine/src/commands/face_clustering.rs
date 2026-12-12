use crate::util::error::{bail, ensure, format_err};
use std::collections::{BTreeSet, HashMap, HashSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Instant;

use crate::ipc::{
    sink::Sink, EngineError, EventPayload, FaceClusteringResult, IpcEvent, Wrap,
};
use crate::commands::face_review;
use crate::platform::SleepGuard;
use crate::pipeline::face_clustering::{cluster, ClusterAnchor, ClusterAssignment, FaceRow};
use fileid_sqlite::OptionalExtension;

#[path = "face_clustering_skip.rs"]
mod skip;

#[derive(Debug, Clone)]
struct PriorIdentity {
    name: Option<String>,
    title: Option<String>,
    first_name: Option<String>,
    middle_name: Option<String>,
    last_name: Option<String>,
    suffix: Option<String>,
    is_unknown: i64,
    created_at: f64,
    centroid: Option<Vec<f32>>,
    anchor_radius: Option<f32>,
    face_ids: HashSet<i64>,
}

fn decode_centroid(blob: Option<Vec<u8>>) -> Option<Vec<f32>> {
    let blob = blob?;
    if blob.is_empty() || blob.len() % 4 != 0 {
        return None;
    }
    let mut centroid = Vec::with_capacity(blob.len() / 4);
    for chunk in blob.as_chunks::<4>().0 {
        let value = f32::from_le_bytes(*chunk);
        if !value.is_finite() {
            return None;
        }
        centroid.push(value);
    }
    let norm = centroid
        .iter()
        .map(|value| value * value)
        .sum::<f32>()
        .sqrt();
    if !norm.is_finite() || norm <= f32::MIN_POSITIVE {
        return None;
    }
    for value in &mut centroid {
        *value /= norm;
    }
    Some(centroid)
}

fn resolve_verdict_face(
    conn: &fileid_sqlite::Connection,
    legacy: Option<i64>,
    file_id: Option<i64>,
    bbox: Option<String>,
) -> crate::util::error::Result<Option<i64>> {
    if let (Some(file_id), Some(bbox)) = (file_id, bbox) {
        let mut statement = conn.prepare(
            "SELECT id FROM face_prints WHERE file_id = ?1 AND bbox = ?2 ORDER BY id LIMIT 2",
        )?;
        let ids = statement
            .query_map(fileid_sqlite::params![file_id, bbox], |row| row.get::<_, i64>(0))?
            .collect::<fileid_sqlite::Result<Vec<_>>>()?;
        match ids.as_slice() {
            [id] => return Ok(Some(*id)),
            [_, _, ..] => bail!("different-people verdict anchor is ambiguous"),
            [] => {}
        }
    }
    let Some(legacy) = legacy else {
        return Ok(None);
    };
    conn.query_row(
        "SELECT id FROM face_prints WHERE id = ?1",
        [legacy],
        |row| row.get::<_, i64>(0),
    )
    .optional()
    .map_err(Into::into)
}

const MAX_DIFFERENT_VERDICTS: usize = 100_000;

fn load_different_verdict_pairs(
    conn: &fileid_sqlite::Connection,
) -> crate::util::error::Result<HashSet<(i64, i64)>> {
    let mut statement = conn.prepare(
        "SELECT face_a, face_b, file_a, bbox_a, file_b, bbox_b \
         FROM face_verifications \
         WHERE same_person = 0 \
           AND ((face_a IS NOT NULL AND face_b IS NOT NULL) \
                OR (file_a IS NOT NULL AND bbox_a IS NOT NULL \
                    AND file_b IS NOT NULL AND bbox_b IS NOT NULL)) \
         ORDER BY person_a ASC, person_b ASC \
         LIMIT 100001",
    )?;
    let rows = statement
        .query_map([], |row| {
            Ok((
                row.get::<_, Option<i64>>(0)?,
                row.get::<_, Option<i64>>(1)?,
                row.get::<_, Option<i64>>(2)?,
                row.get::<_, Option<String>>(3)?,
                row.get::<_, Option<i64>>(4)?,
                row.get::<_, Option<String>>(5)?,
            ))
        })?
        .collect::<fileid_sqlite::Result<Vec<_>>>()?;
    if rows.len() > MAX_DIFFERENT_VERDICTS {
        bail!("different-people verdict count exceeds the protected clustering limit");
    }
    let mut pairs = BTreeSet::new();
    for (face_a, face_b, file_a, bbox_a, file_b, bbox_b) in rows {
        let (Some(a), Some(b)) = (
            resolve_verdict_face(conn, face_a, file_a, bbox_a)?,
            resolve_verdict_face(conn, face_b, file_b, bbox_b)?,
        ) else {
            continue;
        };
        if a == b {
            bail!("different-people verdict resolves both anchors to one face");
        }
        pairs.insert(if a < b { (a, b) } else { (b, a) });
    }
    Ok(pairs.into_iter().collect())
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct ManualMergeConstraint {
    person_a: i64,
    person_b: i64,
    face_a: i64,
    face_b: i64,
}

fn load_manual_merge_constraints(
    conn: &fileid_sqlite::Connection,
) -> crate::util::error::Result<Vec<ManualMergeConstraint>> {
    let mut statement = conn.prepare(
        "SELECT person_a, person_b, face_a, face_b, file_a, bbox_a, file_b, bbox_b \
         FROM face_verifications \
         WHERE same_person = 1 AND vlm_model = 'user-merged' \
           AND ((face_a IS NOT NULL AND face_b IS NOT NULL) \
                OR (file_a IS NOT NULL AND bbox_a IS NOT NULL \
                    AND file_b IS NOT NULL AND bbox_b IS NOT NULL)) \
         ORDER BY person_a ASC, person_b ASC \
         LIMIT 100001",
    )?;
    let rows = statement
        .query_map([], |row| {
            Ok((
                row.get::<_, i64>(0)?,
                row.get::<_, i64>(1)?,
                row.get::<_, Option<i64>>(2)?,
                row.get::<_, Option<i64>>(3)?,
                row.get::<_, Option<i64>>(4)?,
                row.get::<_, Option<String>>(5)?,
                row.get::<_, Option<i64>>(6)?,
                row.get::<_, Option<String>>(7)?,
            ))
        })?
        .collect::<fileid_sqlite::Result<Vec<_>>>()?;
    if rows.len() > MAX_DIFFERENT_VERDICTS {
        bail!("manual-merge constraint count exceeds protected clustering limit");
    }
    let mut constraints = Vec::new();
    for (person_a, person_b, face_a, face_b, file_a, bbox_a, file_b, bbox_b) in rows {
        let (Some(face_a), Some(face_b)) = (
            resolve_verdict_face(conn, face_a, file_a, bbox_a)?,
            resolve_verdict_face(conn, face_b, file_b, bbox_b)?,
        ) else {
            continue;
        };
        if face_a == face_b || person_a == person_b {
            continue;
        }
        constraints.push(ManualMergeConstraint {
            person_a,
            person_b,
            face_a,
            face_b,
        });
    }
    Ok(constraints)
}

fn manual_merge_owner_map(
    constraints: &[ManualMergeConstraint],
    face_to_owner: &HashMap<i64, i64>,
    existing_person_ids: &HashSet<i64>,
) -> (HashMap<i64, i64>, HashSet<i64>) {
    let mut person_ids: Vec<i64> = constraints
        .iter()
        .flat_map(|constraint| [constraint.person_a, constraint.person_b])
        .collect();
    person_ids.sort_unstable();
    person_ids.dedup();
    let index_by_person: HashMap<i64, usize> = person_ids
        .iter()
        .enumerate()
        .map(|(index, &person_id)| (person_id, index))
        .collect();
    let mut parent: Vec<usize> = (0..person_ids.len()).collect();
    fn root(parent: &mut [usize], mut index: usize) -> usize {
        while parent[index] != index {
            parent[index] = parent[parent[index]];
            index = parent[index];
        }
        index
    }
    for constraint in constraints {
        let a = root(&mut parent, index_by_person[&constraint.person_a]);
        let b = root(&mut parent, index_by_person[&constraint.person_b]);
        if a != b {
            let (keep, drop) = if person_ids[a] <= person_ids[b] {
                (a, b)
            } else {
                (b, a)
            };
            parent[drop] = keep;
        }
    }
    let mut people_by_root: HashMap<usize, BTreeSet<i64>> = HashMap::new();
    let mut faces_by_root: HashMap<usize, BTreeSet<i64>> = HashMap::new();
    for constraint in constraints {
        let component = root(&mut parent, index_by_person[&constraint.person_a]);
        people_by_root
            .entry(component)
            .or_default()
            .extend([constraint.person_a, constraint.person_b]);
        faces_by_root
            .entry(component)
            .or_default()
            .extend([constraint.face_a, constraint.face_b]);
    }
    let mut owner_by_face = HashMap::new();
    let mut manual_owner_ids = HashSet::new();
    let mut canonical_by_current_owner = HashMap::new();
    for (component, component_faces) in faces_by_root {
        let current_owners: BTreeSet<i64> = component_faces
            .iter()
            .filter_map(|face_id| face_to_owner.get(face_id).copied())
            .collect();
        let canonical_owner = if current_owners.is_empty() {
            let existing: Vec<i64> = people_by_root[&component]
                .iter()
                .copied()
                .filter(|person_id| existing_person_ids.contains(person_id))
                .collect();
            (existing.len() == 1).then_some(existing[0])
        } else {
            current_owners
                .iter()
                .copied()
                .find(|owner_id| {
                    people_by_root[&component].contains(owner_id)
                        && existing_person_ids.contains(owner_id)
                })
                .or_else(|| {
                    current_owners
                        .iter()
                        .copied()
                        .find(|owner_id| existing_person_ids.contains(owner_id))
                })
        };
        let Some(canonical_owner) = canonical_owner else {
            continue;
        };
        manual_owner_ids.insert(canonical_owner);
        canonical_by_current_owner.insert(canonical_owner, canonical_owner);
        for owner_id in current_owners {
            canonical_by_current_owner.insert(owner_id, canonical_owner);
        }
        for face_id in component_faces {
            owner_by_face.insert(face_id, canonical_owner);
        }
    }
    for (&face_id, &owner_id) in face_to_owner {
        if let Some(&canonical_owner) = canonical_by_current_owner.get(&owner_id) {
            owner_by_face.insert(face_id, canonical_owner);
        }
    }
    (owner_by_face, manual_owner_ids)
}

fn validate_persist_plan(
    conn: &fileid_sqlite::Connection,
    assignments: &[ClusterAssignment],
    anchors: &[ClusterAnchor],
) -> crate::util::error::Result<()> {
    let mut anchor_by_cluster = HashMap::new();
    let mut anchor_cluster_by_face = HashMap::new();
    for anchor in anchors {
        if anchor_by_cluster.insert(anchor.cluster_id, anchor).is_some()
            || anchor_cluster_by_face
                .insert(anchor.anchor_face_id, anchor.cluster_id)
                .is_some()
        {
            bail!("face clustering produced duplicate persistence anchors");
        }
    }
    let mut seen_faces = HashSet::new();
    let mut matched_anchors = HashSet::new();
    let mut counts: HashMap<i32, u32> = HashMap::new();
    for assignment in assignments {
        if !seen_faces.insert(assignment.face_id)
            || !anchor_by_cluster.contains_key(&assignment.cluster_id)
        {
            bail!("face clustering persistence plan is stale or incomplete");
        }
        *counts.entry(assignment.cluster_id).or_default() += 1;
        if anchor_cluster_by_face.get(&assignment.face_id) == Some(&assignment.cluster_id) {
            matched_anchors.insert(assignment.face_id);
        }
    }
    let mut current_count = 0i64;
    for chunk in assignments.chunks(900) {
        let placeholders = std::iter::repeat_n("?", chunk.len()).collect::<Vec<_>>().join(",");
        let sql = format!("SELECT COUNT(*) FROM face_prints WHERE id IN ({placeholders})");
        current_count += conn.query_row(
            &sql,
            fileid_sqlite::params_from_iter(chunk.iter().map(|assignment| assignment.face_id)),
            |row| row.get::<_, i64>(0),
        )?;
    }
    if current_count != assignments.len() as i64 {
        bail!("face clustering persistence plan references stale faces");
    }
    for anchor in anchors {
        if counts.get(&anchor.cluster_id).copied().unwrap_or(0) != anchor.member_count
            || !matched_anchors.contains(&anchor.anchor_face_id)
        {
            bail!("face clustering persistence anchor does not match its members");
        }
    }
    Ok(())
}

fn protected_owner_ids_to_preserve(
    protected_owner_ids: &HashSet<i64>,
    unknown_owner_ids: &HashSet<i64>,
    pool_face_ids: &HashSet<i64>,
    face_to_owner: &HashMap<i64, i64>,
) -> HashSet<i64> {
    let owners_with_faces: HashSet<i64> = face_to_owner.values().copied().collect();
    let mut preserve = unknown_owner_ids.clone();
    preserve.extend(
        protected_owner_ids
            .iter()
            .copied()
            .filter(|owner_id| !owners_with_faces.contains(owner_id)),
    );
    preserve.extend(face_to_owner.iter().filter_map(|(&face_id, &owner_id)| {
        (protected_owner_ids.contains(&owner_id) && !pool_face_ids.contains(&face_id))
            .then_some(owner_id)
    }));
    preserve
}

fn matched_pool_face_count(
    assignments: &[ClusterAssignment],
    cid_to_person: &HashMap<i32, i64>,
    pool_face_ids: &HashSet<i64>,
    preserved_pool_face_count: usize,
) -> usize {
    assignments
        .iter()
        .filter(|assignment| {
            pool_face_ids.contains(&assignment.face_id)
                && cid_to_person.contains_key(&assignment.cluster_id)
        })
        .count()
        + preserved_pool_face_count
}

fn match_prior_identities(
    assignments: &[ClusterAssignment],
    identity_anchors: &HashMap<i32, crate::pipeline::face_clustering::IdentityAnchor>,
    priors: &HashMap<i64, PriorIdentity>,
) -> HashMap<i32, i64> {
    let mut faces_by_cluster: HashMap<i32, HashSet<i64>> = HashMap::new();
    for assignment in assignments {
        faces_by_cluster
            .entry(assignment.cluster_id)
            .or_default()
            .insert(assignment.face_id);
    }
    let mut prior_ids: Vec<i64> = priors.keys().copied().collect();
    prior_ids.sort_unstable();
    let mut overlap_candidates = Vec::new();
    for prior_id in &prior_ids {
        let prior = &priors[prior_id];
        if prior.face_ids.is_empty() {
            continue;
        }
        let mut best: Option<(usize, i32)> = None;
        for (&cluster_id, face_ids) in &faces_by_cluster {
            let overlap = prior.face_ids.intersection(face_ids).count();
            if overlap == 0 {
                continue;
            }
            let candidate = (overlap, std::cmp::Reverse(cluster_id));
            if best
                .map(|(count, id)| candidate > (count, std::cmp::Reverse(id)))
                .unwrap_or(true)
            {
                best = Some((overlap, cluster_id));
            }
        }
        let threshold = prior.face_ids.len().div_ceil(2).max(1);
        if let Some((overlap, cluster_id)) = best.filter(|(overlap, _)| *overlap >= threshold) {
            overlap_candidates.push((overlap, *prior_id, cluster_id));
        }
    }
    overlap_candidates.sort_by(|a, b| {
        b.0.cmp(&a.0)
            .then_with(|| a.1.cmp(&b.1))
            .then_with(|| a.2.cmp(&b.2))
    });
    let mut claimed_priors = HashSet::new();
    let mut claimed_clusters = HashSet::new();
    let mut matched = HashMap::new();
    for (_, prior_id, cluster_id) in overlap_candidates {
        if claimed_priors.contains(&prior_id) || claimed_clusters.contains(&cluster_id) {
            continue;
        }
        claimed_priors.insert(prior_id);
        claimed_clusters.insert(cluster_id);
        matched.insert(cluster_id, prior_id);
    }

    let mut centroid_candidates = Vec::new();
    for prior_id in prior_ids {
        if claimed_priors.contains(&prior_id) {
            continue;
        }
        let prior = &priors[&prior_id];
        let (Some(prior_centroid), Some(radius)) =
            (prior.centroid.as_ref(), prior.anchor_radius)
        else {
            continue;
        };
        if !radius.is_finite() || !(0.0..=1.0).contains(&radius) {
            continue;
        }
        for (&cluster_id, anchor) in identity_anchors {
            if claimed_clusters.contains(&cluster_id)
                || prior_centroid.len() != anchor.centroid.len()
            {
                continue;
            }
            let similarity: f32 = prior_centroid
                .iter()
                .zip(&anchor.centroid)
                .map(|(a, b)| a * b)
                .sum();
            if similarity.is_finite() && similarity >= radius {
                centroid_candidates.push((similarity, prior_id, cluster_id));
            }
        }
    }
    centroid_candidates.sort_by(|a, b| {
        b.0.total_cmp(&a.0)
            .then_with(|| a.1.cmp(&b.1))
            .then_with(|| a.2.cmp(&b.2))
    });
    for (_, prior_id, cluster_id) in centroid_candidates {
        if claimed_priors.contains(&prior_id) || claimed_clusters.contains(&cluster_id) {
            continue;
        }
        claimed_priors.insert(prior_id);
        claimed_clusters.insert(cluster_id);
        matched.insert(cluster_id, prior_id);
    }
    matched
}

fn insert_cluster_person(
    conn: &fileid_sqlite::Connection,
    inherited: Option<&PriorIdentity>,
    anchor: &ClusterAnchor,
    identity_anchor: &crate::pipeline::face_clustering::IdentityAnchor,
    file_count: i64,
    now: f64,
) -> fileid_sqlite::Result<i64> {
    let centroid_blob: Vec<u8> = identity_anchor
        .centroid
        .iter()
        .flat_map(|value| value.to_le_bytes())
        .collect();
    let created = inherited.map(|identity| identity.created_at).unwrap_or(now);
    conn.execute(
        "INSERT INTO persons \
           (name, title, first_name, middle_name, last_name, suffix, is_unknown, \
            representative_face_id, file_count, created_at, centroid, anchor_radius, \
            last_clustered_at) \
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)",
        fileid_sqlite::params![
            inherited.and_then(|identity| identity.name.clone()),
            inherited.and_then(|identity| identity.title.clone()),
            inherited.and_then(|identity| identity.first_name.clone()),
            inherited.and_then(|identity| identity.middle_name.clone()),
            inherited.and_then(|identity| identity.last_name.clone()),
            inherited.and_then(|identity| identity.suffix.clone()),
            inherited.map(|identity| identity.is_unknown).unwrap_or(0),
            anchor.anchor_face_id,
            file_count,
            created,
            centroid_blob,
            identity_anchor.anchor_radius as f64,
            now,
        ],
    )?;
    Ok(conn.last_insert_rowid())
}

/// A cluster inheriting a named identity keeps that person's id; any other keeps the stored person owning most of its
/// faces. Each id goes to one cluster and people outside this pass are never reused, so unchanged faces stay untouched.
fn reusable_person_ids(
    assignments: &[ClusterAssignment],
    stored_owner_by_face: &HashMap<i64, i64>,
    inherited_person_by_cluster: &HashMap<i32, i64>,
    preserve_owner_ids: &HashSet<i64>,
) -> HashMap<i32, i64> {
    let mut reused: HashMap<i32, i64> = HashMap::new();
    let mut taken: HashSet<i64> = HashSet::new();
    let mut inherited: Vec<(i32, i64)> = inherited_person_by_cluster.iter().map(|(&cluster, &person)| (cluster, person)).collect();
    inherited.sort_unstable();
    for (cluster, person) in inherited {
        if !preserve_owner_ids.contains(&person) && taken.insert(person) {
            reused.insert(cluster, person);
        }
    }
    let mut overlap: HashMap<(i32, i64), usize> = HashMap::new();
    for assignment in assignments {
        if let Some(&owner) = stored_owner_by_face.get(&assignment.face_id)
            && !preserve_owner_ids.contains(&owner)
        {
            *overlap.entry((assignment.cluster_id, owner)).or_default() += 1;
        }
    }
    let mut ranked: Vec<(usize, i32, i64)> = overlap.into_iter().map(|((cluster, owner), count)| (count, cluster, owner)).collect();
    ranked.sort_unstable_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)).then(a.2.cmp(&b.2)));
    for (_, cluster, owner) in ranked {
        if !reused.contains_key(&cluster) && !taken.contains(&owner) {
            taken.insert(owner);
            reused.insert(cluster, owner);
        }
    }
    reused
}

struct PersistPlan<'a> {
    assignments: &'a [ClusterAssignment],
    anchors: &'a [ClusterAnchor],
    identity_anchor_by_cluster: &'a HashMap<i32, crate::pipeline::face_clustering::IdentityAnchor>,
    inherited_person_by_cluster: &'a HashMap<i32, i64>,
    prior_by_person: &'a HashMap<i64, PriorIdentity>,
    file_ids_by_cluster: &'a HashMap<i32, HashSet<i64>>,
    reused_person_by_cluster: &'a HashMap<i32, i64>,
    stored_owner_by_face: &'a HashMap<i64, i64>,
    preserve_owner_ids: &'a HashSet<i64>,
}

/// People outside the pass stay byte-for-byte intact; others are rewritten in place or removed, and only faces whose
/// person changes are updated (each fires a trigger).
fn persist_clusters(tx: &fileid_sqlite::Connection, plan: &PersistPlan<'_>, now: f64) -> crate::util::error::Result<HashMap<i32, i64>> {
    tx.execute_batch(
        "CREATE TEMP TABLE IF NOT EXISTS face_cluster_preserve (id INTEGER PRIMARY KEY);\
         DELETE FROM face_cluster_preserve;\
         CREATE TEMP TABLE IF NOT EXISTS face_cluster_keep (id INTEGER PRIMARY KEY);\
         DELETE FROM face_cluster_keep;",
    )?;
    {
        let mut preserve = tx.prepare("INSERT INTO face_cluster_preserve(id) VALUES (?1)")?;
        let mut keep = tx.prepare("INSERT OR IGNORE INTO face_cluster_keep(id) VALUES (?1)")?;
        for person_id in plan.preserve_owner_ids {
            preserve.execute([person_id])?;
            keep.execute([person_id])?;
        }
        for person_id in plan.reused_person_by_cluster.values() {
            ensure!(!plan.preserve_owner_ids.contains(person_id), "face clustering tried to reuse a preserved person");
            keep.execute([person_id])?;
        }
    }
    // A person keeping its row is still new to review queues and other people's observations: clear what deleting the
    // row used to clear through its foreign keys.
    tx.execute_batch(
        "DELETE FROM face_review_candidates WHERE person_id NOT IN (SELECT id FROM face_cluster_preserve);\
         UPDATE face_review_candidates SET runner_up_person_id = NULL \
            WHERE runner_up_person_id IS NOT NULL AND runner_up_person_id NOT IN (SELECT id FROM face_cluster_preserve);\
         DELETE FROM face_merge_suggestions WHERE person_id NOT IN (SELECT id FROM face_cluster_preserve) \
            OR other_person_id NOT IN (SELECT id FROM face_cluster_preserve);\
         DELETE FROM face_split_suggestions WHERE person_id NOT IN (SELECT id FROM face_cluster_preserve);\
         UPDATE catalog_observations SET person_id = NULL \
            WHERE person_id IS NOT NULL AND person_id NOT IN (SELECT id FROM face_cluster_preserve) \
              AND (id NOT LIKE 'faceprint:%' \
                   OR NOT EXISTS (SELECT 1 FROM face_prints fp WHERE fp.id = CAST(substr(catalog_observations.id, 11) AS INTEGER)));",
    )?;

    let mut cid_to_person: HashMap<i32, i64> = HashMap::new();
    for anchor in plan.anchors {
        let identity_anchor = plan
            .identity_anchor_by_cluster
            .get(&anchor.cluster_id)
            .ok_or_else(|| format_err!("missing identity anchor for cluster"))?;
        // One prior identity may span several new clusters when a different-person verdict separates its old faces;
        // exactly one inherits it.
        let inherited = plan
            .inherited_person_by_cluster
            .get(&anchor.cluster_id)
            .and_then(|person_id| plan.prior_by_person.get(person_id));
        let file_count = plan
            .file_ids_by_cluster
            .get(&anchor.cluster_id)
            .map(|file_ids| file_ids.len() as i64)
            .unwrap_or_default();
        let person_id = write_cluster_person(
            tx,
            plan.reused_person_by_cluster.get(&anchor.cluster_id).copied(),
            inherited,
            anchor,
            identity_anchor,
            file_count,
            now,
        )?;
        tx.execute("INSERT OR IGNORE INTO face_cluster_keep(id) VALUES (?1)", [person_id])?;
        cid_to_person.insert(anchor.cluster_id, person_id);
    }

    let mut target_by_face: HashMap<i64, i64> = HashMap::with_capacity(plan.assignments.len());
    for assignment in plan.assignments {
        if let Some(&person_id) = cid_to_person.get(&assignment.cluster_id) {
            target_by_face.insert(assignment.face_id, person_id);
        }
    }
    let mut changes: Vec<(i64, Option<i64>)> = Vec::new();
    for (&face_id, &target) in &target_by_face {
        if plan.stored_owner_by_face.get(&face_id) != Some(&target) {
            changes.push((face_id, Some(target)));
        }
    }
    for (&face_id, owner) in plan.stored_owner_by_face {
        if !plan.preserve_owner_ids.contains(owner) && !target_by_face.contains_key(&face_id) {
            changes.push((face_id, None));
        }
    }
    changes.sort_unstable();
    {
        let mut update = tx.prepare("UPDATE face_prints SET person_id = ?1 WHERE id = ?2")?;
        for (face_id, person_id) in &changes {
            update.execute(fileid_sqlite::params![person_id, face_id])?;
        }
    }
    fileid_log::info!(changed = changes.len(), assigned = target_by_face.len(), "[CLUSTER] updated faces whose person changed");
    tx.execute("DELETE FROM persons WHERE id NOT IN (SELECT id FROM face_cluster_keep)", [])?;
    tx.execute_batch("DROP TABLE face_cluster_preserve; DROP TABLE face_cluster_keep;")?;
    Ok(cid_to_person)
}

fn write_cluster_person(
    conn: &fileid_sqlite::Connection,
    reuse: Option<i64>,
    inherited: Option<&PriorIdentity>,
    anchor: &ClusterAnchor,
    identity_anchor: &crate::pipeline::face_clustering::IdentityAnchor,
    file_count: i64,
    now: f64,
) -> crate::util::error::Result<i64> {
    let Some(person_id) = reuse else {
        return Ok(insert_cluster_person(conn, inherited, anchor, identity_anchor, file_count, now)?);
    };
    let centroid_blob: Vec<u8> = identity_anchor.centroid.iter().flat_map(|value| value.to_le_bytes()).collect();
    let changed = conn.execute(
        "UPDATE persons SET name=?1, title=?2, first_name=?3, middle_name=?4, last_name=?5, suffix=?6, is_unknown=?7, \
            representative_face_id=?8, file_count=?9, created_at=?10, centroid=?11, anchor_radius=?12, last_clustered_at=?13 \
         WHERE id=?14",
        fileid_sqlite::params![
            inherited.and_then(|identity| identity.name.clone()),
            inherited.and_then(|identity| identity.title.clone()),
            inherited.and_then(|identity| identity.first_name.clone()),
            inherited.and_then(|identity| identity.middle_name.clone()),
            inherited.and_then(|identity| identity.last_name.clone()),
            inherited.and_then(|identity| identity.suffix.clone()),
            inherited.map(|identity| identity.is_unknown).unwrap_or(0),
            anchor.anchor_face_id,
            file_count,
            inherited.map(|identity| identity.created_at).unwrap_or(now),
            centroid_blob,
            identity_anchor.anchor_radius as f64,
            now,
            person_id,
        ],
    )?;
    ensure!(changed == 1, "face clustering lost the person row it meant to keep");
    Ok(person_id)
}

/// File ids, and so face ids, follow the order a scan finishes files. The grouping stages see each face's rank in path and
/// box order instead, so every tie they break on a face id breaks the same way on every scan of the same files.
struct FaceRanks {
    ids: Vec<i64>,
    rank_of: HashMap<i64, i64>,
}

impl FaceRanks {
    fn assign(faces: &mut [FaceRow]) -> Self {
        let ids: Vec<i64> = faces.iter().map(|face| face.face_id).collect();
        let rank_of = ids.iter().zip(1..).map(|(&face_id, rank)| (face_id, rank)).collect();
        for (face, rank) in faces.iter_mut().zip(1..) {
            face.face_id = rank;
        }
        Self { ids, rank_of }
    }

    /// A face outside the pool (a verdict endpoint, say) keeps its id negated, so it never meets a rank.
    fn rank(&self, face_id: i64) -> i64 {
        self.rank_of.get(&face_id).copied().unwrap_or(-face_id)
    }

    fn face_id(&self, rank: i64) -> i64 {
        usize::try_from(rank - 1).ok().and_then(|index| self.ids.get(index)).copied().unwrap_or(-rank)
    }

    fn pair(&self, a: i64, b: i64) -> (i64, i64) {
        let (a, b) = (self.rank(a), self.rank(b));
        (a.min(b), a.max(b))
    }

    fn keys(&self, by_face: &HashMap<i64, i64>) -> HashMap<i64, i64> {
        by_face.iter().map(|(&face_id, &value)| (self.rank(face_id), value)).collect()
    }

    fn restore(
        &self,
        faces: &mut [FaceRow],
        mut assignments: Vec<ClusterAssignment>,
        mut anchors: Vec<ClusterAnchor>,
    ) -> (Vec<ClusterAssignment>, Vec<ClusterAnchor>) {
        for face in faces.iter_mut() {
            face.face_id = self.face_id(face.face_id);
        }
        for assignment in &mut assignments {
            assignment.face_id = self.face_id(assignment.face_id);
        }
        for anchor in &mut anchors {
            anchor.anchor_face_id = self.face_id(anchor.anchor_face_id);
        }
        (assignments, anchors)
    }
}

fn release_active_before_terminal(active: &AtomicBool) {
    active.store(false, Ordering::Release);
}

#[derive(Default)]
struct FaceSpaceCheck {
    space: Option<(String, String)>,
    count: usize,
}

impl FaceSpaceCheck {
    fn admit(
        &mut self,
        blob: &[u8],
        model: Option<String>,
        processing: Option<String>,
        revision: Option<&str>,
        current: Option<&str>,
    ) -> crate::util::error::Result<()> {
        let compatible = model.as_ref().is_some_and(|v| !v.is_empty())
            && processing.as_ref().is_some_and(|v| !v.is_empty())
            && revision.is_some_and(|v| !v.is_empty())
            && revision == current
            && blob.len() == 512;
        ensure!(compatible, "Face caches need a compatible refresh before clustering; existing People were preserved.");
        let key = (model.unwrap_or_default(), processing.unwrap_or_default());
        ensure!(self.space.as_ref().is_none_or(|s| *s == key), "Mixed face-model or processing spaces cannot be compared; existing People were preserved.");
        self.space = Some(key);
        let norm: f64 = blob
            .as_chunks::<4>()
            .0
            .iter()
            .map(|v| f64::from(f32::from_le_bytes(*v)).powi(2))
            .sum();
        ensure!(norm.is_finite() && (0.95..=1.05).contains(&norm), "Invalid face vector; existing People were preserved.");
        self.count += 1;
        ensure!(self.count <= 200_000, "Face clustering exceeds the safe batch size; existing People were preserved.");
        Ok(())
    }
}

/// Refuses to recluster unless every face cache shares one current model and processing space with valid unit vectors,
/// so incompatible embeddings never reshape existing People.
pub(crate) fn ensure_compatible_face_space(conn: &fileid_sqlite::Connection) -> crate::util::error::Result<Option<(String, String)>> {
    let mut stmt = conn.prepare(
        "SELECT fp.arcface_embedding, fp.embedding_model, fp.processing_version, fp.source_revision, r.revision \
         FROM face_prints fp LEFT JOIN catalog_revisions r ON r.file_id=fp.file_id \
         WHERE fp.arcface_embedding IS NOT NULL AND COALESCE(fp.excluded,0)=0 ORDER BY fp.id",
    )?;
    let mut cursor = stmt.query([])?;
    let mut check = FaceSpaceCheck::default();
    while let Some(row) = cursor.next()? {
        let blob = row.get_ref(0)?.as_blob()?;
        let revision: Option<String> = row.get(3)?;
        let current: Option<String> = row.get(4)?;
        check.admit(blob, row.get(1)?, row.get(2)?, revision.as_deref(), current.as_deref())?;
    }
    Ok(check.space)
}

fn run_portable(db: &crate::util::sync::Mutex<fileid_sqlite::Connection>) -> crate::util::error::Result<FaceClusteringResult> {
        let started = Instant::now();
        let count: u64 = db.lock().query_row("SELECT COUNT(*) FROM face_prints WHERE arcface_embedding IS NOT NULL AND COALESCE(excluded,0)=0", [], |row| row.get(0))?;
        let _lease = crate::resource_scheduler::ResourceScheduler::shared().reserve(
            crate::resource_scheduler::Demand { memory_mb: 64 + count.saturating_mul(4096).div_ceil(1_048_576), cpu: 1, io: 1 },
            crate::resource_scheduler::Priority::Background, || false)?;

        // PHASE 1 holds the writer lock only for reads so the multi-second cluster() pass runs lock-free; consolidate()
        // runs in phase 3 under the persist lock so its name-based auto-merge guard sees the persist's snapshot. The
        // single-flight guard (main.rs) stops two runs racing; a face inserted between phases lands with person_id=NULL
        // for the next run.
        let mut faces: Vec<FaceRow>;
        let space;
        let quality_floor: f32;
        let held: HashSet<i64>;
        {
            let conn = db.lock();
            let mut check = FaceSpaceCheck::default();

            // Quality gate (FILEID_FACE_CLUSTER_MIN_QUALITY, 0 disables): low-quality faces give non-discriminative
            // embeddings (same-person cosine ~0.14 vs different-person ~0.16) and chain through hub faces into
            // low-cohesion mega-cones. Gated faces stay UNCLUSTERED (person_id NULL): searchable, never in a bad
            // cluster. face_quality is YuNet score × landmark geometry. 0.33 was calibrated on the 41,855-face Family
            // Photos catalog (2026-08-08): it separated every labelled negative and kept the clear same-person pair.
            let min_cluster_quality: f32 = std::env::var("FILEID_FACE_CLUSTER_MIN_QUALITY")
                .ok()
                .and_then(|s| s.trim().parse::<f32>().ok())
                .filter(|v| v.is_finite())
                .map(|v| v.clamp(0.0, 1.0))
                .unwrap_or(0.33);
            quality_floor = min_cluster_quality;
            {
                let mut stmt = conn.prepare(
                    "SELECT fp.id, fp.file_id, f.content_hash, fp.arcface_embedding, \
                            COALESCE(fp.face_quality, 0.0), fp.embedding_model, fp.processing_version, \
                            fp.source_revision, r.revision, f.id, f.path_text, fp.bbox \
                     FROM face_prints fp \
                     LEFT JOIN files f ON f.id = fp.file_id \
                     LEFT JOIN catalog_revisions r ON r.file_id = fp.file_id \
                     WHERE fp.arcface_embedding IS NOT NULL AND COALESCE(fp.excluded, 0) = 0 \
                     ORDER BY fp.id ASC",
                )?;
                let mut keyed: Vec<(String, String, FaceRow)> = Vec::new();
                let mut rows = stmt.query([])?;
                while let Some(r) = rows.next()? {
                    let blob: Vec<u8> = r.get(3)?;
                    let revision: Option<String> = r.get(7)?;
                    let current: Option<String> = r.get(8)?;
                    check.admit(&blob, r.get(5)?, r.get(6)?, revision.as_deref(), current.as_deref())?;
                    if r.get::<_, Option<i64>>(9)?.is_none() {
                        continue;
                    }
                    let id: i64 = r.get(0)?;
                    let file_id: i64 = r.get(1)?;
                    let content_hash: Option<Vec<u8>> = r.get(2)?;
                    let quality: f64 = r.get(4)?;
                    if (quality as f32) < min_cluster_quality {
                        continue;
                    }
                    if blob.len() % 4 != 0 || blob.is_empty() {
                        continue;
                    }
                    let mut embedding = Vec::with_capacity(blob.len() / 4);
                    for chunk in blob.as_chunks::<4>().0 {
                        embedding
                            .push(f32::from_le_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]));
                    }
                    let norm = embedding
                        .iter()
                        .map(|value| value * value)
                        .sum::<f32>()
                        .sqrt();
                    if !norm.is_finite()
                        || norm <= f32::MIN_POSITIVE
                        || embedding.iter().any(|value| !value.is_finite())
                    {
                        continue;
                    }
                    for value in &mut embedding {
                        *value /= norm;
                    }
                    keyed.push((
                        r.get::<_, Option<String>>(10)?.unwrap_or_default(),
                        r.get::<_, Option<String>>(11)?.unwrap_or_default(),
                        FaceRow {
                            face_id: id,
                            file_id,
                            content_hash,
                            embedding,
                            quality: quality as f32,
                        },
                    ));
                }
                // Ids follow the order scans finish, and pass 2 updates centroids face by face, so faces go in path and
                // box order.
                crate::util::sort::sort_by(&mut keyed, |a, b| {
                    a.0.cmp(&b.0).then_with(|| a.1.cmp(&b.1)).then_with(|| a.2.face_id.cmp(&b.2.face_id))
                });
                faces = keyed.into_iter().map(|(_, _, face)| face).collect();
            }

            space = check.space;
            held = match &space {
                Some((model, processing)) => {
                    face_review::holdout(&conn, model, processing, f64::from(min_cluster_quality))?
                }
                None => HashSet::new(),
            };
            faces.retain(|face| !held.contains(&face.face_id));

            // The identity snapshot is read in PHASE 3 under the persist lock: a People-tab edit committed during the
            // lock-free phase 2 must be carried forward, not clobbered by a stale capture.
            drop(conn);
        }
        if let Some((model, processing)) = &space
            && let Some(adapter) = super::face_adapter::prepare(db, model, processing, f64::from(quality_floor))
        {
            for face in &mut faces {
                face.embedding = adapter.apply(&face.embedding);
            }
        }
        let face_count = faces.len() as u64;
        // Auto-consolidation is deferred to PHASE 3 so its name-based auto-merge guard uses the under-lock snapshot,
        // not one a rename could invalidate.
        let ranks = FaceRanks::assign(&mut faces);
        let (assignments, _raw_anchors) = cluster(&faces);

        let conn = db.lock();
        let tx = conn.unchecked_transaction()?;

        // Read under the persist lock and before the DELETE: re-clustering drops and re-creates persons, so names and
        // 'not this person' verdicts must carry forward from a read including any edit committed during phase 2. Each
        // new cluster re-attaches the prior person owning the MAJORITY of its faces (ties go to the anchor face's
        // owner).
        let mut prior_by_person: HashMap<i64, PriorIdentity> = HashMap::new();
        let mut face_to_owner: HashMap<i64, i64> = HashMap::new();
        let mut face_to_prior: HashMap<i64, i64> = HashMap::new();
        let mut stored_owner_by_face: HashMap<i64, i64> = HashMap::new();
        {
            let mut stmt = tx.prepare(
                "SELECT id, name, title, first_name, middle_name, last_name, suffix, \
                        COALESCE(is_unknown, 0), created_at, centroid, anchor_radius \
                 FROM persons \
                 WHERE name IS NOT NULL OR title IS NOT NULL OR first_name IS NOT NULL \
                    OR middle_name IS NOT NULL OR last_name IS NOT NULL OR suffix IS NOT NULL \
                    OR COALESCE(is_unknown, 0) = 1",
            )?;
            let rows = stmt.query_map([], |r| {
                Ok((
                    r.get::<_, i64>(0)?,
                    PriorIdentity {
                        name: r.get(1)?,
                        title: r.get(2)?,
                        first_name: r.get(3)?,
                        middle_name: r.get(4)?,
                        last_name: r.get(5)?,
                        suffix: r.get(6)?,
                        is_unknown: r.get(7)?,
                        created_at: r.get(8)?,
                        centroid: decode_centroid(r.get(9)?),
                        anchor_radius: r
                            .get::<_, Option<f64>>(10)?
                            .map(|value| value as f32)
                            .filter(|value| value.is_finite()),
                        face_ids: HashSet::new(),
                    },
                ))
            })?;
            for row in rows {
                let (id, ident) = row?;
                prior_by_person.insert(id, ident);
            }
        }
                {
                    let mut stmt =
                        tx.prepare("SELECT id, person_id FROM face_prints WHERE person_id IS NOT NULL")?;
            let rows = stmt.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?)))?;
            for row in rows {
                let (face_id, pid) = row?;
                face_to_owner.insert(face_id, pid);
                stored_owner_by_face.insert(face_id, pid);
                if prior_by_person.contains_key(&pid) {
                    face_to_prior.insert(face_id, pid);
                    if let Some(prior) = prior_by_person.get_mut(&pid) {
                        prior.face_ids.insert(face_id);
                    }
                        }
                    }
                }
                let manual_constraints = load_manual_merge_constraints(&tx)?;
                let existing_person_ids: HashSet<i64> = {
                    let mut statement = tx.prepare("SELECT id FROM persons")?;
                    
                    statement
                        .query_map([], |row| row.get::<_, i64>(0))?
                        .collect::<fileid_sqlite::Result<_>>()?
                };
                let (manual_owner_by_face, manual_owner_ids) = manual_merge_owner_map(
                    &manual_constraints,
                    &face_to_owner,
                    &existing_person_ids,
                );
                for &owner_id in &manual_owner_ids {
                    if prior_by_person.contains_key(&owner_id) {
                        continue;
                    }
                    let identity = tx
                        .query_row(
                            "SELECT name, title, first_name, middle_name, last_name, suffix, \
                                    COALESCE(is_unknown, 0), created_at, centroid, anchor_radius \
                             FROM persons WHERE id = ?1",
                            [owner_id],
                            |row| {
                                Ok(PriorIdentity {
                                    name: row.get(0)?,
                                    title: row.get(1)?,
                                    first_name: row.get(2)?,
                                    middle_name: row.get(3)?,
                                    last_name: row.get(4)?,
                                    suffix: row.get(5)?,
                                    is_unknown: row.get(6)?,
                                    created_at: row.get(7)?,
                                    centroid: decode_centroid(row.get(8)?),
                                    anchor_radius: row
                                        .get::<_, Option<f64>>(9)?
                                        .map(|value| value as f32)
                                        .filter(|value| value.is_finite()),
                                    face_ids: HashSet::new(),
                                })
                            },
                        )
                        .optional()?;
                    if let Some(identity) = identity {
                        prior_by_person.insert(owner_id, identity);
                    }
                }
                for (&face_id, &owner_id) in &manual_owner_by_face {
                    face_to_owner.insert(face_id, owner_id);
                    let Some(prior) = prior_by_person.get_mut(&owner_id) else {
                        continue;
                    };
                    face_to_prior.insert(face_id, owner_id);
                    prior.face_ids.insert(face_id);
                }
                let verdict_pairs = load_different_verdict_pairs(&tx)?;
        let verdict_owner_ids: HashSet<i64> = verdict_pairs
            .iter()
            .flat_map(|&(a, b)| [a, b])
            .filter_map(|face_id| face_to_owner.get(&face_id).copied())
            .collect();
        let pool_face_ids: HashSet<i64> = ranks.ids.iter().copied().collect();
        let protected_owner_ids: HashSet<i64> = prior_by_person
            .keys()
            .copied()
            .chain(verdict_owner_ids.iter().copied())
            .collect();
        let unknown_owner_ids: HashSet<i64> = prior_by_person
            .iter()
            .filter_map(|(&person_id, identity)| (identity.is_unknown != 0).then_some(person_id))
            .collect();
        let preserve_owner_ids = protected_owner_ids_to_preserve(
            &protected_owner_ids,
            &unknown_owner_ids,
            &pool_face_ids,
            &face_to_owner,
        );
        let excluded_face_ids: HashSet<i64> = face_to_owner
            .iter()
            .filter_map(|(&face_id, &owner_id)| {
                preserve_owner_ids.contains(&owner_id).then_some(face_id)
            })
            .collect();
        // A different-people verdict endpoint owned by a preserved identity is dropped from the pool (that owner is
        // kept separate via the preserve set); keeping the pair would make the blocked-set build and
        // validate_protected_clusters fail closed on a face that legitimately left the partition, permanently breaking
        // the People tab since clustering re-fires after every scan. Retain only pairs whose BOTH endpoints remain in
        // the pool.
        let verdict_pairs: HashSet<(i64, i64)> = verdict_pairs
            .into_iter()
            .filter(|&(a, b)| {
                !excluded_face_ids.contains(&a) && !excluded_face_ids.contains(&b)
            })
            .collect();
        face_to_prior.retain(|_, owner_id| !preserve_owner_ids.contains(owner_id));
                let mut bucket_owner_by_face: HashMap<i64, i64> = face_to_owner
                    .iter()
                    .filter_map(|(&face_id, &owner_id)| {
                        (!preserve_owner_ids.contains(&owner_id)
                    && (prior_by_person.contains_key(&owner_id)
                        || verdict_owner_ids.contains(&owner_id)))
                .then_some((face_id, owner_id))
                    })
                    .collect();
                bucket_owner_by_face.extend(
                    manual_owner_by_face
                        .into_iter()
                        .filter(|(face_id, owner_id)| {
                            pool_face_ids.contains(face_id)
                                && !preserve_owner_ids.contains(owner_id)
                        }),
                );
        let bucket_owner_by_face: HashMap<i64, i64> = ranks.keys(&bucket_owner_by_face);
        let face_to_prior: HashMap<i64, i64> = ranks.keys(&face_to_prior);
        let face_to_owner: HashMap<i64, i64> = ranks.keys(&face_to_owner);
        let verdict_pairs: HashSet<(i64, i64)> = verdict_pairs.iter().map(|&(a, b)| ranks.pair(a, b)).collect();
        let excluded_ranks: HashSet<i64> = excluded_face_ids.iter().map(|&face_id| ranks.rank(face_id)).collect();
                let (assignments, anchors) =
            crate::pipeline::face_clustering::partition_protected_clusters_excluding(
                &faces,
                assignments,
                &bucket_owner_by_face,
                &verdict_pairs,
                &excluded_ranks,
            );

        let protected_faces: HashSet<i64> = bucket_owner_by_face
            .keys()
            .copied()
            .chain(verdict_pairs.iter().flat_map(|&(a, b)| [a, b]))
            .collect();
        let protected_clusters = crate::pipeline::face_clustering::protected_cluster_ids(
            &assignments,
            &protected_faces,
        );
        let before_bimodal_split = anchors.len();
        let (assignments, anchors) =
            crate::pipeline::face_clustering::split_bimodal_mega_clusters(
                &faces,
                assignments,
                anchors,
                &protected_clusters,
            );
        if anchors.len() != before_bimodal_split {
            fileid_log::info!(
                before = before_bimodal_split,
                after = anchors.len(),
                split = anchors.len() - before_bimodal_split,
                "[CLUSTER] split strongly bimodal mega-clusters"
            );
        }

        // Auto-consolidate near-certain duplicate clusters the over-split-safe clusterer left fragmented, under the
        // persist lock so the verification-aware blocked set is built from the same snapshot the persist uses.
        // Protected prior owners and explicit different-people anchors were partitioned earlier and remain transitive
        // cannot-links.
        let (assignments, anchors) = {
            let threshold = crate::pipeline::face_clustering::automerge_threshold();
            let cluster_of: HashMap<i64, i32> =
                assignments.iter().map(|a| (a.face_id, a.cluster_id)).collect();
            let mut blocked: std::collections::HashSet<(i32, i32)> =
                std::collections::HashSet::new();

            for &(face_a, face_b) in &verdict_pairs {
                let (Some(&cluster_a), Some(&cluster_b)) =
                    (cluster_of.get(&face_a), cluster_of.get(&face_b))
                else {
                    bail!("different-people verdict endpoint left the protected partition");
                };
                if cluster_a == cluster_b {
                    bail!("different-people verdict collapsed before consolidation");
                }
                blocked.insert(if cluster_a < cluster_b {
                    (cluster_a, cluster_b)
                } else {
                    (cluster_b, cluster_a)
                });
            }
            let protected_owner_by_cluster =
                crate::pipeline::face_clustering::protected_owner_by_cluster(
                    &face_to_prior,
                    &cluster_of,
                )
                .map_err(crate::util::error::Error::msg)?;

            let before = anchors.len();
            let (a, an) =
                crate::pipeline::face_clustering::consolidate_with_protected_owners(
                    &faces,
                    assignments,
                    anchors,
                    &blocked,
                    &protected_owner_by_cluster,
                    threshold,
                );
            if an.len() != before {
                fileid_log::info!(
                    before,
                    after = an.len(),
                    merged = before - an.len(),
                    threshold,
                    "[CLUSTER] auto-consolidated near-duplicate clusters"
                );
            }
            let recovery_cluster_of: HashMap<i64, i32> = a
                .iter()
                .map(|assignment| (assignment.face_id, assignment.cluster_id))
                .collect();
            let recovery_blocked: HashSet<(i32, i32)> = verdict_pairs
                .iter()
                .filter_map(|&(face_a, face_b)| {
                    let (&cluster_a, &cluster_b) = (
                        recovery_cluster_of.get(&face_a)?,
                        recovery_cluster_of.get(&face_b)?,
                    );
                    (cluster_a != cluster_b).then_some(if cluster_a < cluster_b {
                        (cluster_a, cluster_b)
                    } else {
                        (cluster_b, cluster_a)
                    })
                })
                .collect();
            let recovery_owners =
                crate::pipeline::face_clustering::protected_owner_by_cluster(
                    &face_to_prior,
                    &recovery_cluster_of,
                )
                .map_err(crate::util::error::Error::msg)?;
            let recovery_blocked_targets: HashSet<i32> = face_to_owner
                .iter()
                .filter_map(|(face_id, owner_id)| {
                    unknown_owner_ids
                        .contains(owner_id)
                        .then(|| recovery_cluster_of.get(face_id).copied())
                        .flatten()
                })
                .collect();
            let before_recovery = an.len();
            let (a, an) = crate::pipeline::face_clustering::recover_small_fragments(
                &faces,
                a,
                an,
                &recovery_blocked,
                &recovery_owners,
                &recovery_blocked_targets,
            );
            if an.len() != before_recovery {
                fileid_log::info!(
                    before = before_recovery,
                    after = an.len(),
                    recovered = before_recovery - an.len(),
                    threshold =
                        crate::pipeline::face_clustering::fragment_recovery_threshold(),
                    max_fragment_faces =
                        crate::pipeline::face_clustering::fragment_recovery_max_faces(),
                    margin = crate::pipeline::face_clustering::fragment_recovery_margin(),
                    "[CLUSTER] recovered unambiguous small identity fragments"
                );
            }
            // Suppress unresolved low-quality micro-clusters only after recovery, so corroborated doubleton fragments
            // can join a recurring identity.
            let always_keep = crate::pipeline::face_clustering::protected_cluster_ids(
                &a,
                &protected_faces,
            );
            let outlier_floor = crate::pipeline::face_clustering::outlier_cosine_floor();
            let before_outlier_suppression = a.len();
            let (a, an) =
                crate::pipeline::face_clustering::suppress_embedding_outliers_with_keep(
                    &faces,
                    a,
                    an,
                    outlier_floor,
                    &always_keep,
                );
            if a.len() != before_outlier_suppression {
                fileid_log::info!(
                    before = before_outlier_suppression,
                    after = a.len(),
                    suppressed = before_outlier_suppression - a.len(),
                    outlier_floor,
                    "[CLUSTER] suppressed low-similarity embedding outliers"
                );
            }
            let min_size = crate::pipeline::face_clustering::min_cluster_size();
            let q_floor = crate::pipeline::face_clustering::solo_quality_floor();
            let before_supp = an.len();
            let (a, an) =
                crate::pipeline::face_clustering::suppress_low_quality_micro_clusters_with_keep(
                    &faces,
                    a,
                    an,
                    min_size,
                    q_floor,
                    &always_keep,
                );
            if an.len() != before_supp {
                fileid_log::info!(
                    before = before_supp,
                    after = an.len(),
                    suppressed = before_supp - an.len(),
                    min_size,
                    q_floor,
                    "[CLUSTER] suppressed low-quality micro-clusters"
                );
            }
            crate::pipeline::face_clustering::validate_protected_clusters(
                &a,
                &face_to_prior,
                &verdict_pairs,
            )
            .map_err(crate::util::error::Error::msg)?;
            (a, an)
        };

        let identity_anchor_by_cluster: HashMap<i32, crate::pipeline::face_clustering::IdentityAnchor> =
            crate::pipeline::face_clustering::identity_anchors(&faces, &assignments)
                .into_iter()
                .map(|anchor| (anchor.cluster_id, anchor))
                .collect();
        let (assignments, anchors) = ranks.restore(&mut faces, assignments, anchors);
        validate_persist_plan(&tx, &assignments, &anchors)?;
        if identity_anchor_by_cluster.len() != anchors.len() {
            bail!("face clustering could not derive every identity anchor");
        }
        let inheritance_priors: HashMap<i64, PriorIdentity> = prior_by_person
            .iter()
            .filter(|(person_id, _)| !preserve_owner_ids.contains(person_id))
            .map(|(&person_id, identity)| (person_id, identity.clone()))
            .collect();
        let inherited_person_by_cluster =
            match_prior_identities(&assignments, &identity_anchor_by_cluster, &inheritance_priors);
        let cluster_by_face: HashMap<i64, i32> = assignments
            .iter()
            .map(|assignment| (assignment.face_id, assignment.cluster_id))
            .collect();
        let mut file_ids_by_cluster: HashMap<i32, HashSet<i64>> = HashMap::new();
        for face in &faces {
            if let Some(&cluster_id) = cluster_by_face.get(&face.face_id) {
                file_ids_by_cluster
                    .entry(cluster_id)
                    .or_default()
                    .insert(face.file_id);
            }
        }
        let preserved_pool_face_count = faces
            .iter()
            .filter(|face| excluded_face_ids.contains(&face.face_id))
            .count();
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs_f64())
            .unwrap_or(0.0);
        let reused_person_by_cluster = reusable_person_ids(
            &assignments,
            &stored_owner_by_face,
            &inherited_person_by_cluster,
            &preserve_owner_ids,
        );
        let cid_to_person = persist_clusters(
            &tx,
            &PersistPlan {
                assignments: &assignments,
                anchors: &anchors,
                identity_anchor_by_cluster: &identity_anchor_by_cluster,
                inherited_person_by_cluster: &inherited_person_by_cluster,
                prior_by_person: &prior_by_person,
                file_ids_by_cluster: &file_ids_by_cluster,
                reused_person_by_cluster: &reused_person_by_cluster,
                stored_owner_by_face: &stored_owner_by_face,
                preserve_owner_ids: &preserve_owner_ids,
            },
            now,
        )?;
        face_review::mark_pool(&tx, faces.iter().map(|face| &face.face_id), now)?;
        if let Some((model, processing)) = &space {
            let stats = face_review::assess(&tx, &held, model, processing, &face_review::Settings::from_env(), now)?;
            if stats != face_review::AssessStats::default() {
                fileid_log::info!(queued = stats.queued, assigned = stats.assigned, unmatched = stats.unmatched, "[CLUSTER] assessed new faces for review");
            }
            let (merges, splits) = super::face_queues::refresh(&tx, model, processing, &super::face_queues::QueueSettings::from_env(), now)?;
            fileid_log::info!(merges, splits, "[CLUSTER] stored merge and split suggestions");
        }
        let review_queued = face_review::pending_count(&tx)?;
        let person_count = crate::read::people::active_person_count(&tx)?;
        tx.commit()?;

        // Faces left person_id=NULL: never clustered, or their micro-cluster was suppressed (below min size / quality).
        let matched = matched_pool_face_count(
            &assignments,
            &cid_to_person,
            &pool_face_ids,
            preserved_pool_face_count,
        );
        Ok(FaceClusteringResult {
            person_count,
            face_count,
            unmatched_faces: face_count.saturating_sub(matched as u64),
            duration_seconds: started.elapsed().as_secs_f64(),
            deferred_faces: None,
            review_queued: Some(review_queued),
        })
}

/// Faces wait for a person and the catalog is not exactly as the last
/// finished pass left it, so a rescan that found nothing new starts nothing.
#[cfg(any(test, all(target_os = "macos", feature = "apple-adapters")))]
pub(crate) fn needed_after_scan(db: &crate::util::sync::Mutex<fileid_sqlite::Connection>) -> bool {
    skip::with_reader(db, |conn| {
        let waiting: bool = conn
            .query_row("SELECT EXISTS(SELECT 1 FROM face_prints WHERE person_id IS NULL)", [], |row| row.get(0))
            .unwrap_or(false);
        waiting && skip::unchanged(conn).is_none()
    })
}

/// Marks a pass accepted, before it waits behind a scan, so a quit while it waits still resumes it. If the pass is
/// dropped without ever starting (a paused scan refused it), the marker is cleared.
pub(crate) struct PendingPass {
    db: std::sync::Arc<crate::util::sync::Mutex<fileid_sqlite::Connection>>,
    waiting: bool,
}

impl PendingPass {
    pub(crate) fn started(&mut self) {
        self.waiting = false;
    }
}

impl Drop for PendingPass {
    fn drop(&mut self) {
        if self.waiting {
            skip::with_reader(&self.db, skip::mark_finished);
        }
    }
}

pub(crate) fn mark_pending(db: &std::sync::Arc<crate::util::sync::Mutex<fileid_sqlite::Connection>>) -> PendingPass {
    skip::with_reader(db, skip::mark_running);
    PendingPass { db: db.clone(), waiting: true }
}

/// A pass the app or engine cut off (quit mid-grouping) left its marker: faces still wait and nothing changed them
/// since, so grouping resumes at launch, finishing only what is left. A marker with nothing waiting is cleared.
#[cfg(any(test, all(target_os = "macos", feature = "apple-adapters")))]
pub(crate) fn interrupted_pass_to_resume(db: &crate::util::sync::Mutex<fileid_sqlite::Connection>) -> bool {
    skip::with_reader(db, |conn| {
        if !skip::was_interrupted(conn) {
            return false;
        }
        let waiting: bool = conn
            .query_row("SELECT EXISTS(SELECT 1 FROM face_prints WHERE person_id IS NULL)", [], |row| row.get(0))
            .unwrap_or(false);
        let needed = waiting && skip::unchanged(conn).is_none();
        if !needed {
            skip::mark_finished(conn);
        }
        needed
    })
}

/// The answer to a pass that cannot embed faces: the model is not installed or does not start. Only said
/// while some face still has no vector (a fully embedded catalog clusters without the model).
#[cfg(all(target_os = "macos", feature = "apple-adapters"))]
fn embedder_problem(db: &crate::util::sync::Mutex<fileid_sqlite::Connection>) -> Option<(&'static str, String)> {
    let unembedded: bool = db
        .lock()
        .query_row("SELECT EXISTS(SELECT 1 FROM face_prints WHERE arcface_embedding IS NULL AND COALESCE(excluded,0)=0)", [], |row| row.get(0))
        .unwrap_or(false);
    if !unembedded {
        return None;
    }
    match crate::apple::faces::shared_sface() {
        Some(Ok(_)) => None,
        Some(Err(error)) => {
            fileid_log::warn!(?error, "face_cluster_embedder_load_failed");
            Some((
                "face_cluster_embedder_load_failed",
                "The face recognition model couldn't start. Quit and reopen FileID. If it keeps happening, download the model again in Settings.".to_string(),
            ))
        }
        None => {
            let bytes = crate::models::manifest::artifact("sface_embedder").map_or(0, |artifact| artifact.approx_bytes);
            Some((
                "face_cluster_no_model",
                format!("The face recognition model isn't installed. Open Settings to download it ({} MB).", bytes.div_ceil(1_000_000)),
            ))
        }
    }
}

/// A pass the runtime cancelled (another scan took over) is not a failure: the scan that follows groups the faces again.
fn task_did_not_complete(error: &fileid_rt::task::JoinError) -> IpcEvent {
    if error.is_cancelled() {
        fileid_log::info!("face clustering was cancelled; it runs again after the next scan");
        return EngineError::event("face_clustering_cancelled", "FileID will finish grouping faces after the scan.");
    }
    fileid_log::warn!(?error, "face clustering task did not complete");
    EngineError::event("face_clustering_failed", "FileID couldn't finish grouping faces. Try again.")
}

/// Faces read so far and in all while a pass finds them; `None` once it has.
pub(crate) type FindingFaces = Arc<dyn Fn(Option<(usize, usize)>) + Send + Sync>;

/// A pass the engine's shutdown cut short keeps its marker, so the next launch finishes it.
fn stopped_for_shutdown(cancel: &AtomicBool, active: &AtomicBool) -> bool {
    let stopped = cancel.load(Ordering::Acquire);
    if stopped {
        fileid_log::info!("[CLUSTER] grouping stopped for shutdown; it resumes at the next launch");
        release_active_before_terminal(active);
    }
    stopped
}

pub(crate) async fn handle_run_face_clustering(
    sink: Sink,
    db: std::sync::Arc<crate::util::sync::Mutex<fileid_sqlite::Connection>>,
    active: Arc<AtomicBool>,
    cancel: Arc<AtomicBool>,
    #[cfg_attr(not(all(target_os = "macos", feature = "apple-adapters")), allow(unused_variables))] finding: FindingFaces,
) {
    let _sleep = SleepGuard::acquire();
    skip::with_reader(&db, skip::mark_running);
    if stopped_for_shutdown(&cancel, &active) {
        return;
    }
    #[cfg(all(target_os = "macos", feature = "apple-adapters"))]
    {
        let problem_db = db.clone();
        if let Ok(Some((kind, message))) = fileid_rt::task::spawn_blocking(move || embedder_problem(&problem_db)).await {
            sink.send(EngineError::event(kind, message)).await;
        }
        let extract_db = db.clone();
        let report = finding.clone();
        let stop = cancel.clone();
        let _ = fileid_rt::task::spawn_blocking(move || {
            crate::apple::faces::extract_before_clustering(&extract_db, &|| stop.load(Ordering::Acquire), &|done, total| report(Some((done, total))));
        })
        .await;
        finding(None);
    }
    if stopped_for_shutdown(&cancel, &active) {
        return;
    }
    let started = Instant::now();
    let skip_db = db.clone();
    if let Ok(Some(mut remembered)) = fileid_rt::task::spawn_blocking(move || skip::with_reader(&skip_db, skip::unchanged)).await {
        fileid_log::info!("[CLUSTER] nothing changed since the last pass; skipped");
        remembered.duration_seconds = started.elapsed().as_secs_f64();
        skip::with_reader(&db, skip::mark_finished);
        release_active_before_terminal(&active);
        sink.send(IpcEvent::now(EventPayload::FaceClusteringComplete(Wrap::new(remembered)))).await;
        return;
    }
    let mac_db = db.clone();
    let stop = cancel.clone();
    let mac = fileid_rt::task::spawn_blocking(move || {
        let space = super::face_clustering_mac::selected_space(&mac_db.lock())?;
        let Some(outcome) = super::face_clustering_mac::run(&mac_db, &space, &|| stop.load(Ordering::Acquire)) else {
            return Some(None);
        };
        skip::with_reader(&mac_db, |conn| match outcome.error {
            None => skip::remember(conn, &outcome.result),
            Some(_) => skip::forget(conn),
        });
        Some(Some(outcome))
    })
    .await;
    match mac {
        Ok(None) => {}
        Ok(Some(None)) => {
            stopped_for_shutdown(&cancel, &active);
            return;
        }
        Ok(Some(Some(outcome))) => {
            skip::with_reader(&db, skip::mark_finished);
            release_active_before_terminal(&active);
            if let Some((kind, message)) = outcome.error {
                sink.send(EngineError::event(kind, message)).await;
            }
            sink.send(IpcEvent::now(EventPayload::FaceClusteringComplete(Wrap::new(outcome.result)))).await;
            return;
        }
        Err(err) => {
            if !err.is_cancelled() {
                skip::with_reader(&db, skip::mark_finished);
            }
            release_active_before_terminal(&active);
            sink.send(task_did_not_complete(&err)).await;
            return;
        }
    }
    let finished_db = db.clone();
    let result = fileid_rt::task::spawn_blocking(move || {
        let result = run_portable(&db);
        skip::with_reader(&db, |conn| match &result {
            Ok(result) => skip::remember(conn, result),
            Err(_) => skip::forget(conn),
        });
        result
    })
    .await;

    if !matches!(&result, Err(err) if err.is_cancelled()) {
        skip::with_reader(&finished_db, skip::mark_finished);
    }
    release_active_before_terminal(&active);
    match result {
        Ok(Ok(r)) => {
            sink.send(IpcEvent::now(EventPayload::FaceClusteringComplete(
                Wrap::new(r),
            )))
            .await;
        }
        Ok(Err(err)) => {
            fileid_log::warn!(?err, "face clustering failed");
            sink.send(EngineError::event(
                "face_clustering_failed",
                "FileID couldn't finish grouping faces. Try again.",
            ))
            .await;
        }
        Err(err) => {
            // Emit an error so the app's auto-trigger gate is released even if the closure panics; a JoinError
            // otherwise fires no completion and auto-clustering sticks for the session.
            sink.send(task_did_not_complete(&err)).await;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pass_starts_after_a_scan_only_while_faces_wait_for_a_person_and_the_catalog_moved() {
        let directory = std::env::temp_dir().join(format!("fileid-after-scan-{}", crate::util::uuid::Uuid::new_v4()));
        std::fs::create_dir(&directory).unwrap();
        let db = crate::util::sync::Mutex::new(crate::db::open_writer(&directory.join("catalog.sqlite")).unwrap());
        assert!(!needed_after_scan(&db), "no faces");
        db.lock()
            .execute_batch(
                "INSERT INTO files(id,path_text,path_hash,size_bytes,modified_at,scanned_at,kind,extension) VALUES (1,'/a.jpg',1,100,10,0,'image','jpg');
                 INSERT INTO persons(id,name,created_at) VALUES(1,'Ann',1);
                 INSERT INTO face_prints(id,file_id,person_id,print_data,bbox) VALUES (10,1,1,x'00','0.1,0.1,0.2,0.2');",
            )
            .unwrap();
        assert!(!needed_after_scan(&db), "every face has a person");
        db.lock()
            .execute("INSERT INTO face_prints(id,file_id,person_id,print_data,bbox) VALUES (20,1,NULL,x'00','0.3,0.3,0.2,0.2')", [])
            .unwrap();
        assert!(needed_after_scan(&db), "a face waits for a person and no pass has run");
        let result = FaceClusteringResult { person_count: 1, face_count: 2, unmatched_faces: 1, duration_seconds: 1.0, deferred_faces: None, review_queued: Some(0) };
        skip::remember(&db.lock(), &result);
        assert!(!needed_after_scan(&db), "a rescan that changed nothing starts nothing");
        db.lock()
            .execute("INSERT INTO face_prints(id,file_id,person_id,print_data,bbox) VALUES (30,1,NULL,x'00','0.5,0.5,0.1,0.1')", [])
            .unwrap();
        assert!(needed_after_scan(&db), "a new face starts a pass");
        let _ = std::fs::remove_dir_all(&directory);
    }

    fn catalog_with_waiting_face() -> (std::path::PathBuf, std::sync::Arc<crate::util::sync::Mutex<fileid_sqlite::Connection>>) {
        let directory = std::env::temp_dir().join(format!("fileid-resume-{}", crate::util::uuid::Uuid::new_v4()));
        std::fs::create_dir(&directory).unwrap();
        let db = std::sync::Arc::new(crate::util::sync::Mutex::new(crate::db::open_writer(&directory.join("catalog.sqlite")).unwrap()));
        db.lock()
            .execute_batch(
                "INSERT INTO files(id,path_text,path_hash,size_bytes,modified_at,scanned_at,kind,extension) VALUES (1,'/a.jpg',1,100,10,0,'image','jpg');
                 INSERT INTO face_prints(id,file_id,person_id,print_data,bbox) VALUES (20,1,NULL,x'00','0.3,0.3,0.2,0.2');",
            )
            .unwrap();
        (directory, db)
    }

    #[test]
    fn a_pass_cut_off_by_a_quit_resumes_at_the_next_launch_and_a_finished_one_does_not() {
        let (directory, db) = catalog_with_waiting_face();
        assert!(!interrupted_pass_to_resume(&db), "no pass was ever started");
        let mut pending = mark_pending(&db);
        pending.started();
        assert!(interrupted_pass_to_resume(&db), "the engine stopped with the pass accepted and faces still waiting");
        assert!(interrupted_pass_to_resume(&db), "asking does not use the marker up");
        skip::with_reader(&db, skip::mark_finished);
        assert!(!interrupted_pass_to_resume(&db), "a pass that ended leaves nothing to resume");
        let _ = std::fs::remove_dir_all(&directory);
    }

    #[fileid_rt::test]
    async fn a_pass_stopped_for_shutdown_sends_no_result_and_stays_resumable() {
        let (directory, db) = catalog_with_waiting_face();
        let (sink, mut events) = Sink::channel_for_test(8);
        let active = Arc::new(AtomicBool::new(true));
        let cancel = Arc::new(AtomicBool::new(true));
        let mut pending = mark_pending(&db);
        pending.started();
        handle_run_face_clustering(sink, db.clone(), active.clone(), cancel, Arc::new(|_| {})).await;
        assert!(events.try_recv().is_err(), "a stopped pass reports no result");
        assert!(!active.load(Ordering::Acquire), "a new pass can start");
        assert!(interrupted_pass_to_resume(&db), "the next launch finishes the pass");
        let _ = std::fs::remove_dir_all(&directory);
    }

    #[test]
    fn a_pass_refused_before_it_started_leaves_no_marker_to_resume() {
        let (directory, db) = catalog_with_waiting_face();
        drop(mark_pending(&db));
        assert!(!interrupted_pass_to_resume(&db), "a pass the engine never ran is not an interrupted one");
        let _ = std::fs::remove_dir_all(&directory);
    }

    #[test]
    fn a_marker_with_no_face_waiting_or_nothing_changed_is_cleared_instead_of_resuming() {
        let (directory, db) = catalog_with_waiting_face();
        mark_pending(&db).started();
        db.lock().execute("UPDATE face_prints SET person_id=NULL WHERE id=20", []).unwrap();
        let result = FaceClusteringResult { person_count: 0, face_count: 1, unmatched_faces: 1, duration_seconds: 1.0, deferred_faces: None, review_queued: Some(0) };
        skip::remember(&db.lock(), &result);
        assert!(!interrupted_pass_to_resume(&db), "the catalog is exactly as the last finished pass left it");
        assert!(!skip::with_reader(&db, skip::was_interrupted), "the stale marker is cleared");
        mark_pending(&db).started();
        db.lock().execute_batch("INSERT INTO persons(id,name,created_at) VALUES(1,'Ann',1); UPDATE face_prints SET person_id=1").unwrap();
        assert!(!interrupted_pass_to_resume(&db), "no face waits any more");
        assert!(!skip::with_reader(&db, skip::was_interrupted));
        let _ = std::fs::remove_dir_all(&directory);
    }

    #[test]
    fn terminal_publication_releases_single_flight_first() {
        let active = AtomicBool::new(true);
        release_active_before_terminal(&active);
        assert!(!active.load(Ordering::Acquire));
    }

    fn verdict_db() -> fileid_sqlite::Connection {
        let connection = fileid_sqlite::Connection::open_in_memory().unwrap();
        connection
            .execute_batch(
                "CREATE TABLE face_prints (id INTEGER PRIMARY KEY, file_id INTEGER, bbox TEXT);\
                    CREATE TABLE face_verifications (\
                        person_a INTEGER NOT NULL, person_b INTEGER NOT NULL,\
                        face_a INTEGER, face_b INTEGER, same_person INTEGER,\
                        vlm_model TEXT,\
                        file_a INTEGER, bbox_a TEXT, file_b INTEGER, bbox_b TEXT,\
                        PRIMARY KEY(person_a, person_b)\
                    );",
            )
            .unwrap();
        connection
    }

    fn prior_identity(
        face_ids: impl IntoIterator<Item = i64>,
        centroid: Option<Vec<f32>>,
        anchor_radius: Option<f32>,
    ) -> PriorIdentity {
        PriorIdentity {
            name: Some("Alice".into()),
            title: None,
            first_name: None,
            middle_name: None,
            last_name: None,
            suffix: None,
            is_unknown: 0,
            created_at: 1.0,
            centroid,
            anchor_radius,
            face_ids: face_ids.into_iter().collect(),
        }
    }

    fn identity_anchor(
        cluster_id: i32,
        centroid: Vec<f32>,
    ) -> crate::pipeline::face_clustering::IdentityAnchor {
        crate::pipeline::face_clustering::IdentityAnchor {
            cluster_id,
            centroid,
            anchor_radius: 0.5,
        }
    }

    #[test]
    fn different_verdict_resolves_fresh_stable_anchors() {
        let connection = verdict_db();
        connection
            .execute_batch(
                "INSERT INTO face_prints(id, file_id, bbox) VALUES\
                    (10, 1, 'a'), (20, 2, 'b');\
                 INSERT INTO face_verifications(\
                    person_a, person_b, face_a, face_b, same_person,\
                    file_a, bbox_a, file_b, bbox_b\
                 ) VALUES (100, 200, 1, 2, 0, 1, 'a', 2, 'b');",
            )
            .unwrap();
        let pairs = load_different_verdict_pairs(&connection).unwrap();
        assert_eq!(pairs, [(10, 20)].into_iter().collect());
    }

    #[test]
    fn manual_merge_constraint_resolves_fresh_stable_anchors() {
        let connection = verdict_db();
        connection
            .execute_batch(
                "INSERT INTO face_prints(id, file_id, bbox) VALUES \
                    (10, 1, 'a'), (20, 2, 'b');\
                 INSERT INTO face_verifications(\
                    person_a, person_b, face_a, face_b, same_person, vlm_model,\
                    file_a, bbox_a, file_b, bbox_b\
                 ) VALUES (100, 200, 1, 2, 1, 'user-merged', 1, 'a', 2, 'b');",
            )
            .unwrap();
        assert_eq!(
            load_manual_merge_constraints(&connection).unwrap(),
            [ManualMergeConstraint {
                person_a: 100,
                person_b: 200,
                face_a: 10,
                face_b: 20,
            }]
        );
    }

    #[test]
    fn manual_merge_groups_full_prior_membership_after_raw_resplit() {
        let constraints = [ManualMergeConstraint {
            person_a: 10,
            person_b: 20,
            face_a: 1,
            face_b: 4,
        }];
        let face_to_owner = (1..=6).map(|face_id| (face_id, 20)).collect();
        let (owner_by_face, owner_ids) =
            manual_merge_owner_map(&constraints, &face_to_owner, &HashSet::from([20]));
        assert_eq!(owner_ids, HashSet::from([20]));
        assert_eq!(owner_by_face.len(), 6);

        let faces: Vec<FaceRow> = (1..=6)
            .map(|face_id| FaceRow {
                face_id,
                file_id: face_id,
                content_hash: Some(face_id.to_le_bytes().to_vec()),
                embedding: vec![1.0, 0.0],
                quality: face_id as f32,
            })
            .collect();
        let raw_assignments: Vec<ClusterAssignment> = (1..=6)
            .map(|face_id| ClusterAssignment {
                face_id,
                cluster_id: face_id as i32,
            })
            .collect();
        let (assignments, anchors) =
            crate::pipeline::face_clustering::partition_protected_clusters(
                &faces,
                raw_assignments,
                &owner_by_face,
                &HashSet::new(),
            );
        assert_eq!(anchors.len(), 1);
        assert_eq!(anchors[0].member_count, 6);
        assert!(assignments
            .iter()
            .all(|assignment| assignment.cluster_id == anchors[0].cluster_id));
    }

    #[test]
    fn manual_merge_split_owners_reunify_full_membership_and_keep_cannot_links() {
        let constraints = [ManualMergeConstraint {
            person_a: 10,
            person_b: 20,
            face_a: 1,
            face_b: 2,
        }];
        let split_owners = HashMap::from([(1, 10), (2, 20), (3, 10), (4, 20)]);
        let (owner_by_face, owner_ids) =
            manual_merge_owner_map(&constraints, &split_owners, &HashSet::from([10, 20]));

        assert_eq!(owner_ids, HashSet::from([10]));
        assert_eq!(
            owner_by_face,
            HashMap::from([(1, 10), (2, 10), (3, 10), (4, 10)])
        );
        assert_eq!(
            protected_owner_ids_to_preserve(
                &owner_ids,
                &HashSet::from([10]),
                &HashSet::from([1, 2, 3, 4]),
                &owner_by_face,
            ),
            HashSet::from([10])
        );

        let faces: Vec<FaceRow> = (1..=4)
            .map(|face_id| FaceRow {
                face_id,
                file_id: face_id,
                content_hash: Some(face_id.to_le_bytes().to_vec()),
                embedding: vec![1.0, 0.0],
                quality: 0.9,
            })
            .collect();
        let raw_assignments: Vec<ClusterAssignment> = (1..=4)
            .map(|face_id| ClusterAssignment {
                face_id,
                cluster_id: face_id as i32,
            })
            .collect();
        let (assignments, _) = crate::pipeline::face_clustering::partition_protected_clusters(
            &faces,
            raw_assignments,
            &owner_by_face,
            &HashSet::from([(1, 2)]),
        );
        let cluster_by_face: HashMap<i64, i32> = assignments
            .iter()
            .map(|assignment| (assignment.face_id, assignment.cluster_id))
            .collect();

        assert_eq!(assignments.len(), 4);
        assert_ne!(cluster_by_face[&1], cluster_by_face[&2]);
    }

    #[test]
    fn manual_merge_prefers_historical_metadata_owner_over_lower_split_id() {
        let constraints = [ManualMergeConstraint {
            person_a: 10,
            person_b: 20,
            face_a: 1,
            face_b: 2,
        }];
        let split_owners = HashMap::from([(1, 5), (2, 20), (3, 5), (4, 20)]);

        let (owner_by_face, owner_ids) =
            manual_merge_owner_map(&constraints, &split_owners, &HashSet::from([5, 20]));

        assert_eq!(owner_ids, HashSet::from([20]));
        assert_eq!(
            owner_by_face,
            HashMap::from([(1, 20), (2, 20), (3, 20), (4, 20)])
        );
    }

    #[test]
    fn manual_merge_without_a_live_owner_stays_ambiguous() {
        let constraints = [ManualMergeConstraint {
            person_a: 10,
            person_b: 20,
            face_a: 1,
            face_b: 2,
        }];
        assert!(
            manual_merge_owner_map(&constraints, &HashMap::new(), &HashSet::from([10, 20]))
                .0
                .is_empty()
        );
    }

    #[test]
    fn verdict_limit_fails_closed_before_resolution_work() {
        let mut connection = verdict_db();
        connection
            .execute_batch("INSERT INTO face_prints(id, file_id, bbox) VALUES (1, 1, 'a'), (2, 2, 'b')")
            .unwrap();
        let transaction = connection.transaction().unwrap();
        {
            let mut insert = transaction
                .prepare(
                    "INSERT INTO face_verifications(\
                        person_a, person_b, face_a, face_b, same_person\
                     ) VALUES (?1, ?2, 1, 2, 0)",
                )
                .unwrap();
            for index in 0..=MAX_DIFFERENT_VERDICTS {
                insert
                    .execute(fileid_sqlite::params![index as i64, index as i64 + 200_000])
                    .unwrap();
            }
        }
        transaction.commit().unwrap();
        assert!(load_different_verdict_pairs(&connection).is_err());
    }

    #[test]
    fn production_verdict_schema_without_rows_is_accepted() {
        let connection = verdict_db();
        assert!(load_different_verdict_pairs(&connection).unwrap().is_empty());
    }

    #[test]
    fn protected_owner_outside_pool_or_without_faces_is_preserved() {
        let protected = HashSet::from([10, 20, 30]);
        let unknown = HashSet::from([40]);
        let pool = HashSet::from([1, 3]);
        let face_to_owner = HashMap::from([(1, 10), (2, 20), (3, 40)]);
        assert_eq!(
            protected_owner_ids_to_preserve(&protected, &unknown, &pool, &face_to_owner),
            HashSet::from([20, 30, 40])
        );
    }

    #[test]
    fn one_prior_identity_has_one_deterministic_inheritance_winner() {
        let assignments = vec![
            ClusterAssignment {
                face_id: 70,
                cluster_id: 7,
            },
            ClusterAssignment {
                face_id: 30,
                cluster_id: 3,
            },
        ];
        let priors = HashMap::from([(
            42,
            PriorIdentity {
                name: Some("Alice".into()),
                title: None,
                first_name: None,
                middle_name: None,
                last_name: None,
                suffix: None,
                is_unknown: 0,
                created_at: 1.0,
                centroid: None,
                anchor_radius: None,
                face_ids: HashSet::from([70, 30]),
            },
        )]);
        assert_eq!(
            match_prior_identities(&assignments, &HashMap::new(), &priors),
            HashMap::from([(3, 42)])
        );
    }

    #[test]
    fn overlap_inheritance_requires_half_of_prior_faces_rounded_up() {
        let prior = prior_identity(1..=5, None, None);
        let priors = HashMap::from([(42, prior)]);
        let two_of_five = vec![
            ClusterAssignment {
                face_id: 1,
                cluster_id: 1,
            },
            ClusterAssignment {
                face_id: 2,
                cluster_id: 1,
            },
        ];
        assert!(match_prior_identities(&two_of_five, &HashMap::new(), &priors).is_empty());
        let mut three_of_five = two_of_five;
        three_of_five.push(ClusterAssignment {
            face_id: 3,
            cluster_id: 1,
        });
        assert_eq!(
            match_prior_identities(&three_of_five, &HashMap::new(), &priors),
            HashMap::from([(1, 42)])
        );
    }

    #[test]
    fn centroid_anchor_inherits_after_complete_face_id_churn_at_radius() {
        let assignments = vec![ClusterAssignment {
            face_id: 100,
            cluster_id: 7,
        }];
        let priors = HashMap::from([(42, prior_identity([1, 2], Some(vec![1.0, 0.0]), Some(0.8)))]);
        for (x, expected) in [(0.799, false), (0.8, true), (0.9, true)] {
            let y = (1.0f32 - x * x).sqrt();
            let anchors = HashMap::from([(7, identity_anchor(7, vec![x, y]))]);
            assert_eq!(
                match_prior_identities(&assignments, &anchors, &priors).get(&7) == Some(&42),
                expected
            );
        }
    }

    #[test]
    fn centroid_inheritance_is_global_one_to_one_and_deterministic() {
        let assignments = vec![
            ClusterAssignment {
                face_id: 100,
                cluster_id: 1,
            },
            ClusterAssignment {
                face_id: 200,
                cluster_id: 2,
            },
        ];
        let priors = HashMap::from([
            (10, prior_identity([], Some(vec![1.0, 0.0]), Some(0.5))),
            (20, prior_identity([], Some(vec![0.8, 0.6]), Some(0.5))),
        ]);
        let anchors = HashMap::from([
            (1, identity_anchor(1, vec![1.0, 0.0])),
            (2, identity_anchor(2, vec![0.8, 0.6])),
        ]);
        assert_eq!(
            match_prior_identities(&assignments, &anchors, &priors),
            HashMap::from([(1, 10), (2, 20)])
        );

        let tied_priors = HashMap::from([
            (10, prior_identity([], Some(vec![1.0, 0.0]), Some(0.5))),
            (20, prior_identity([], Some(vec![1.0, 0.0]), Some(0.5))),
        ]);
        assert_eq!(
            match_prior_identities(
                &assignments[..1],
                &HashMap::from([(1, identity_anchor(1, vec![1.0, 0.0]))]),
                &tied_priors,
            ),
            HashMap::from([(1, 10)])
        );
    }

    #[test]
    fn malformed_prior_centroids_fail_closed() {
        assert!(decode_centroid(None).is_none());
        assert!(decode_centroid(Some(vec![0, 1, 2])).is_none());
        assert!(decode_centroid(Some(vec![0; 8])).is_none());
        let mut non_finite = 1.0f32.to_le_bytes().to_vec();
        non_finite.extend_from_slice(&f32::NAN.to_le_bytes());
        assert!(decode_centroid(Some(non_finite)).is_none());
        let decoded = decode_centroid(Some(
            [3.0f32, 4.0]
                .into_iter()
                .flat_map(f32::to_le_bytes)
                .collect(),
        ))
        .unwrap();
        assert!((decoded[0] - 0.6).abs() < 1e-6);
        assert!((decoded[1] - 0.8).abs() < 1e-6);
    }

    #[test]
    fn centroid_inheritance_rejects_wrong_dimensions_and_invalid_radius() {
        let assignments = vec![ClusterAssignment {
            face_id: 100,
            cluster_id: 1,
        }];
        let anchors = HashMap::from([(1, identity_anchor(1, vec![1.0, 0.0]))]);
        for prior in [
            prior_identity([], Some(vec![1.0, 0.0, 0.0]), Some(0.5)),
            prior_identity([], Some(vec![1.0, 0.0]), Some(f32::NAN)),
            prior_identity([], Some(vec![1.0, 0.0]), Some(1.1)),
        ] {
            assert!(match_prior_identities(
                &assignments,
                &anchors,
                &HashMap::from([(42, prior)])
            )
            .is_empty());
        }
    }

    #[test]
    fn matched_count_ignores_out_of_pool_verdict_singletons() {
        let assignments = vec![
            ClusterAssignment { face_id: 1, cluster_id: 1 },
            ClusterAssignment { face_id: 99, cluster_id: 2 },
        ];
        assert_eq!(
            matched_pool_face_count(
                &assignments,
                &HashMap::from([(1, 10), (2, 20)]),
                &HashSet::from([1, 2]),
                1,
            ),
            2
        );
    }

    #[test]
    fn destructive_persistence_sql_rolls_back_atomically() {
        let mut connection = fileid_sqlite::Connection::open_in_memory().unwrap();
        connection
            .execute_batch(
                "PRAGMA foreign_keys = ON;\
                 CREATE TABLE persons (id INTEGER PRIMARY KEY);\
                 CREATE TABLE face_prints (\
                    id INTEGER PRIMARY KEY,\
                    person_id INTEGER REFERENCES persons(id)\
                 );\
                 INSERT INTO persons(id) VALUES (1), (2);\
                 INSERT INTO face_prints(id, person_id) VALUES (10, 1), (20, 2);",
            )
            .unwrap();
        let transaction = connection.transaction().unwrap();
        transaction
            .execute_batch(
                "CREATE TEMP TABLE face_cluster_preserve (id INTEGER PRIMARY KEY);\
                 INSERT INTO face_cluster_preserve(id) VALUES (1);\
                 UPDATE face_prints SET person_id = NULL \
                    WHERE person_id NOT IN (SELECT id FROM face_cluster_preserve);\
                 DELETE FROM persons WHERE id NOT IN (SELECT id FROM face_cluster_preserve);",
            )
            .unwrap();
        transaction.rollback().unwrap();
        assert_eq!(
            connection
                .query_row("SELECT COUNT(*) FROM persons", [], |row| row.get::<_, i64>(0))
                .unwrap(),
            2
        );
        assert_eq!(
            connection
                .query_row(
                    "SELECT COUNT(*) FROM face_prints WHERE person_id IS NOT NULL",
                    [],
                    |row| row.get::<_, i64>(0),
                )
                .unwrap(),
            2
        );
    }

    #[test]
    fn identity_anchor_persistence_round_trips_all_fields() {
        let connection = fileid_sqlite::Connection::open_in_memory().unwrap();
        connection
            .execute_batch(
                "CREATE TABLE persons (\
                    id INTEGER PRIMARY KEY,\
                    name TEXT, title TEXT, first_name TEXT, middle_name TEXT,\
                    last_name TEXT, suffix TEXT, is_unknown INTEGER,\
                    representative_face_id INTEGER, file_count INTEGER, created_at REAL,\
                    centroid BLOB, anchor_radius REAL, last_clustered_at REAL\
                 );",
            )
            .unwrap();
        let mut inherited = prior_identity([1, 2], None, None);
        inherited.name = None;
        inherited.title = Some("Dr.".into());
        inherited.middle_name = Some("Quinn".into());
        inherited.suffix = Some("III".into());
        inherited.created_at = 4.0;
        let mut centroid = vec![0.0; 128];
        centroid[0] = 1.0;
        let identity_anchor =
            crate::pipeline::face_clustering::IdentityAnchor {
                cluster_id: 7,
                centroid,
                anchor_radius: 0.67,
            };
        let anchor = ClusterAnchor {
            cluster_id: 7,
            anchor_face_id: 99,
            member_count: 4,
        };
        let person_id = insert_cluster_person(
            &connection,
            Some(&inherited),
            &anchor,
            &identity_anchor,
            3,
            12.5,
        )
        .unwrap();
        let persisted = connection
            .query_row(
                "SELECT length(centroid), anchor_radius, last_clustered_at, file_count, \
                        created_at, title, middle_name, suffix \
                 FROM persons WHERE id = ?1",
                [person_id],
                |row| {
                    Ok((
                        row.get::<_, i64>(0)?,
                        row.get::<_, f64>(1)?,
                        row.get::<_, f64>(2)?,
                        row.get::<_, i64>(3)?,
                        row.get::<_, f64>(4)?,
                        row.get::<_, String>(5)?,
                        row.get::<_, String>(6)?,
                        row.get::<_, String>(7)?,
                    ))
                },
            )
            .unwrap();
        assert_eq!(persisted.0, 512);
        assert!((persisted.1 - 0.67).abs() < 1e-6);
        assert!((persisted.2 - 12.5).abs() < f64::EPSILON);
        assert_eq!(persisted.3, 3);
        assert!((persisted.4 - 4.0).abs() < f64::EPSILON);
        assert_eq!(&persisted.5, "Dr.");
        assert_eq!(&persisted.6, "Quinn");
        assert_eq!(&persisted.7, "III");
    }

    #[test]
    fn persistence_plan_rejects_missing_anchor_members() {
        let connection = verdict_db();
        connection
            .execute("INSERT INTO face_prints(id, file_id, bbox) VALUES (10, 1, 'a')", [])
            .unwrap();
        let assignments = vec![ClusterAssignment {
            face_id: 10,
            cluster_id: 1,
        }];
        let anchors = vec![ClusterAnchor {
            cluster_id: 1,
            anchor_face_id: 11,
            member_count: 1,
        }];
        assert!(validate_persist_plan(&connection, &assignments, &anchors).is_err());
    }

    #[test]
    fn ambiguous_stable_verdict_anchor_fails_closed() {
        let connection = verdict_db();
        connection
            .execute_batch(
                "INSERT INTO face_prints(id, file_id, bbox) VALUES\
                    (10, 1, 'a'), (11, 1, 'a'), (20, 2, 'b');\
                 INSERT INTO face_verifications(\
                    person_a, person_b, face_a, face_b, same_person,\
                    file_a, bbox_a, file_b, bbox_b\
                 ) VALUES (100, 200, 10, 20, 0, 1, 'a', 2, 'b');",
            )
            .unwrap();
        assert!(load_different_verdict_pairs(&connection).is_err());
    }

    fn persist_fixture() -> fileid_sqlite::Connection {
        let conn = crate::db::test_support::memory_db();
        conn.execute_batch(
            "INSERT INTO files(id,path_text,path_hash,size_bytes,modified_at,scanned_at,kind,extension) VALUES
               (1,'/1.jpg',1,1,1,0,'image','jpg'),(2,'/2.jpg',2,1,1,0,'image','jpg'),(3,'/3.jpg',3,1,1,0,'image','jpg'),
               (4,'/4.jpg',4,1,1,0,'image','jpg'),(5,'/5.jpg',5,1,1,0,'image','jpg'),(6,'/6.jpg',6,1,1,0,'image','jpg'),
               (7,'/7.jpg',7,1,1,0,'image','jpg'),(8,'/8.jpg',8,1,1,0,'image','jpg');
             INSERT INTO catalog_revisions(file_id,revision,processing_version,updated_at) SELECT id,'r','p',0 FROM files;
             INSERT INTO persons(id,name,created_at) VALUES(1,'Ann',5),(2,NULL,6),(3,'Kept',7),(4,NULL,8);
             INSERT INTO face_prints(id,file_id,person_id,print_data,bbox,arcface_embedding,embedding_model,processing_version,source_revision) VALUES
               (10,1,1,x'00','a',zeroblob(512),'m','p','r'),(11,2,1,x'00','a',zeroblob(512),'m','p','r'),
               (20,3,2,x'00','a',zeroblob(512),'m','p','r'),(21,4,2,x'00','a',zeroblob(512),'m','p','r'),
               (30,5,3,x'00','a',zeroblob(512),'m','p','r'),(40,6,NULL,x'00','a',zeroblob(512),'m','p','r'),
               (50,7,4,x'00','a',zeroblob(512),'m','p','r'),(60,8,NULL,x'00','a',zeroblob(512),'m','p','r');
             INSERT INTO face_review_candidates(face_id,person_id,score,reason,runner_up_person_id,namespace,created_at) VALUES
               (40,1,0.5,'suggested',2,'m|p',0),(21,3,0.5,'suggested',1,'m|p',0);
             INSERT INTO face_merge_suggestions VALUES(1,2,0.9,'m|p',0),(3,1,0.9,'m|p',0);
             INSERT INTO face_split_suggestions VALUES(2,0.5,'[]','[]','m|p',0),(3,0.5,'[]','[]','m|p',0);
             INSERT INTO catalog_observations(id,file_id,person_id,source_revision,model_version,confidence) VALUES
               ('track:1',1,1,'r','v',1),('track:3',5,3,'r','v',1),('faceprint:999',1,1,'r','v',1);
             CREATE TEMP TABLE face_writes(face INTEGER);
             CREATE TEMP TRIGGER count_face_writes AFTER UPDATE OF person_id ON face_prints BEGIN INSERT INTO face_writes VALUES(new.id); END;",
        )
        .unwrap();
        conn
    }

    fn persist_fixture_plan(conn: &fileid_sqlite::Connection) -> (HashMap<i32, i64>, Vec<i64>) {
        let assignments = vec![
            ClusterAssignment { face_id: 10, cluster_id: 1 },
            ClusterAssignment { face_id: 11, cluster_id: 1 },
            ClusterAssignment { face_id: 40, cluster_id: 1 },
            ClusterAssignment { face_id: 20, cluster_id: 2 },
            ClusterAssignment { face_id: 50, cluster_id: 3 },
            ClusterAssignment { face_id: 21, cluster_id: 3 },
            ClusterAssignment { face_id: 60, cluster_id: 4 },
        ];
        let anchors = vec![
            ClusterAnchor { cluster_id: 1, anchor_face_id: 10, member_count: 3 },
            ClusterAnchor { cluster_id: 2, anchor_face_id: 20, member_count: 1 },
            ClusterAnchor { cluster_id: 3, anchor_face_id: 50, member_count: 2 },
            ClusterAnchor { cluster_id: 4, anchor_face_id: 60, member_count: 1 },
        ];
        let mut centroid = vec![0.0; 128];
        centroid[0] = 1.0;
        let identity: HashMap<i32, crate::pipeline::face_clustering::IdentityAnchor> = (1..=4)
            .map(|cluster_id| (cluster_id, crate::pipeline::face_clustering::IdentityAnchor { cluster_id, centroid: centroid.clone(), anchor_radius: 0.5 }))
            .collect();
        let mut ann = prior_identity([10, 11], None, None);
        ann.name = Some("Ann".into());
        ann.created_at = 5.0;
        let priors = HashMap::from([(1, ann)]);
        let inherited = HashMap::from([(1, 1)]);
        let stored: HashMap<i64, i64> = HashMap::from([(10, 1), (11, 1), (20, 2), (21, 2), (30, 3), (50, 4)]);
        let preserve = HashSet::from([3]);
        let files: HashMap<i32, HashSet<i64>> = HashMap::from([(1, HashSet::from([1, 2, 6])), (2, HashSet::from([3])), (3, HashSet::from([7, 4]))]);
        let reused = reusable_person_ids(&assignments, &stored, &inherited, &preserve);
        assert_eq!(reused, HashMap::from([(1, 1), (2, 2), (3, 4)]), "a named identity keeps its id; others keep their majority owner's");
        let tx = conn.unchecked_transaction().unwrap();
        let people = persist_clusters(
            &tx,
            &PersistPlan {
                assignments: &assignments,
                anchors: &anchors,
                identity_anchor_by_cluster: &identity,
                inherited_person_by_cluster: &inherited,
                prior_by_person: &priors,
                file_ids_by_cluster: &files,
                reused_person_by_cluster: &reused,
                stored_owner_by_face: &stored,
                preserve_owner_ids: &preserve,
            },
            100.0,
        )
        .unwrap();
        tx.commit().unwrap();
        let mut written: Vec<i64> = conn
            .prepare("SELECT face FROM face_writes ORDER BY face")
            .unwrap()
            .query_map([], |row| row.get(0))
            .unwrap()
            .flatten()
            .collect();
        written.sort_unstable();
        (people, written)
    }

    #[test]
    fn persisting_writes_only_faces_whose_person_changes() {
        let conn = persist_fixture();
        let (people, written) = persist_fixture_plan(&conn);
        assert_eq!(people, HashMap::from([(1, 1), (2, 2), (3, 4), (4, 5)]));
        assert_eq!(written, vec![21, 40, 60], "faces 10, 11, 20, 30 and 50 keep their person and are not rewritten");
        let owners: Vec<(i64, Option<i64>)> = conn
            .prepare("SELECT id, person_id FROM face_prints ORDER BY id")
            .unwrap()
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
            .unwrap()
            .flatten()
            .collect();
        assert_eq!(owners, vec![(10, Some(1)), (11, Some(1)), (20, Some(2)), (21, Some(4)), (30, Some(3)), (40, Some(1)), (50, Some(4)), (60, Some(5))]);
        let rows: Vec<(i64, Option<String>, i64, i64, f64, f64)> = conn
            .prepare("SELECT id,name,representative_face_id,file_count,created_at,last_clustered_at FROM persons ORDER BY id")
            .unwrap()
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get::<_, Option<i64>>(2)?.unwrap_or(0), row.get(3)?, row.get(4)?, row.get::<_, Option<f64>>(5)?.unwrap_or(0.0))))
            .unwrap()
            .flatten()
            .collect();
        assert_eq!(
            rows,
            vec![
                (1, Some("Ann".into()), 10, 3, 5.0, 100.0),
                (2, None, 20, 1, 100.0, 100.0),
                (3, Some("Kept".into()), 0, 0, 7.0, 0.0),
                (4, None, 50, 2, 100.0, 100.0),
                (5, None, 60, 0, 100.0, 100.0),
            ]
        );
        let count = |sql: &str| conn.query_row(sql, [], |row| row.get::<_, i64>(0)).unwrap();
        assert_eq!(count("SELECT COUNT(*) FROM face_review_candidates"), 1, "suggestions for re-formed people are cleared as a delete would");
        assert_eq!(count("SELECT COUNT(*) FROM face_review_candidates WHERE person_id=3 AND runner_up_person_id IS NULL"), 1);
        assert_eq!(count("SELECT COUNT(*) FROM face_merge_suggestions"), 0);
        assert_eq!(count("SELECT COUNT(*) FROM face_split_suggestions WHERE person_id=3"), 1);
        assert_eq!(count("SELECT COUNT(*) FROM face_split_suggestions"), 1);
        assert_eq!(count("SELECT COUNT(*) FROM catalog_observations WHERE id='track:1' AND person_id IS NULL"), 1);
        assert_eq!(count("SELECT COUNT(*) FROM catalog_observations WHERE id='faceprint:999' AND person_id IS NULL"), 1);
        assert_eq!(count("SELECT COUNT(*) FROM catalog_observations WHERE id='track:3' AND person_id=3"), 1);
        assert_eq!(
            count("SELECT COUNT(*) FROM catalog_observations o JOIN face_prints fp ON o.id='faceprint:' || fp.id WHERE o.person_id IS NOT fp.person_id"),
            0,
            "every face observation agrees with its face"
        );
        assert_eq!(count("SELECT COUNT(*) FROM catalog_observations WHERE id LIKE 'faceprint:%'"), 9);
        assert_eq!(count("SELECT COUNT(*) FROM pragma_foreign_key_check"), 0);
    }

    #[test]
    fn people_no_cluster_keeps_are_removed_and_their_faces_released() {
        let conn = persist_fixture();
        let stored: HashMap<i64, i64> = HashMap::from([(10, 1), (11, 1), (20, 2), (21, 2), (30, 3), (50, 4)]);
        let preserve = HashSet::from([3]);
        let tx = conn.unchecked_transaction().unwrap();
        let people = persist_clusters(
            &tx,
            &PersistPlan {
                assignments: &[],
                anchors: &[],
                identity_anchor_by_cluster: &HashMap::new(),
                inherited_person_by_cluster: &HashMap::new(),
                prior_by_person: &HashMap::new(),
                file_ids_by_cluster: &HashMap::new(),
                reused_person_by_cluster: &HashMap::new(),
                stored_owner_by_face: &stored,
                preserve_owner_ids: &preserve,
            },
            100.0,
        )
        .unwrap();
        tx.commit().unwrap();
        assert!(people.is_empty());
        let count = |sql: &str| conn.query_row(sql, [], |row| row.get::<_, i64>(0)).unwrap();
        assert_eq!(count("SELECT COUNT(*) FROM persons"), 1);
        assert_eq!(count("SELECT COUNT(*) FROM face_prints WHERE person_id IS NOT NULL"), 1);
        assert_eq!(count("SELECT COUNT(*) FROM face_writes"), 5);
    }

    /// `persist_clusters` clears by hand what deleting a person row clears through foreign keys: a new reference to
    /// `persons` or a new column must be added there too.
    #[test]
    fn the_person_schema_the_in_place_rewrite_assumes_is_unchanged() {
        let conn = crate::db::test_support::memory_db();
        let mut references: Vec<(String, String, String)> = conn
            .prepare(
                "SELECT m.name, f.\"from\", f.on_delete FROM sqlite_master m, pragma_foreign_key_list(m.name) f \
                 WHERE m.type='table' AND f.\"table\"='persons'",
            )
            .unwrap()
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))
            .unwrap()
            .flatten()
            .collect();
        references.sort();
        let expected = [
            ("catalog_observations", "person_id", "SET NULL"),
            ("face_merge_suggestions", "other_person_id", "CASCADE"),
            ("face_merge_suggestions", "person_id", "CASCADE"),
            ("face_prints", "person_id", "NO ACTION"),
            ("face_review_candidates", "person_id", "CASCADE"),
            ("face_review_candidates", "runner_up_person_id", "SET NULL"),
            ("face_split_suggestions", "person_id", "CASCADE"),
        ];
        assert_eq!(references, expected.map(|(a, b, c)| (a.to_string(), b.to_string(), c.to_string())).to_vec());
        let mut columns: Vec<String> =
            conn.prepare("SELECT name FROM pragma_table_info('persons')").unwrap().query_map([], |row| row.get(0)).unwrap().flatten().collect();
        columns.sort();
        assert_eq!(
            columns,
            [
                "anchor_radius", "centroid", "created_at", "file_count", "first_name", "id", "is_unknown", "last_clustered_at",
                "last_name", "middle_name", "name", "representative_face_id", "suffix", "title"
            ]
        );
    }

    fn add_face(conn: &fileid_sqlite::Connection, id: i64, axis: usize, tilt: f32) {
        let mut vector = vec![0f32; 128];
        vector[axis] = 1.0;
        vector[100 + (id as usize % 20)] = tilt;
        let norm = vector.iter().map(|v| v * v).sum::<f32>().sqrt();
        let blob: Vec<u8> = vector.iter().flat_map(|v| (v / norm).to_le_bytes()).collect();
        conn.execute(
            "INSERT INTO files(id,path_text,path_hash,size_bytes,modified_at,scanned_at,kind,extension) VALUES(?1,?2,?1,1,1,0,'image','jpg')",
            fileid_sqlite::params![id, format!("/{id}.jpg")],
        )
        .unwrap();
        conn.execute("INSERT INTO catalog_revisions(file_id,revision,processing_version,updated_at) VALUES(?1,'r','p',0)", [id]).unwrap();
        conn.execute(
            "INSERT INTO face_prints(id,file_id,print_data,bbox,arcface_embedding,face_quality,embedding_model,processing_version,source_revision) \
             VALUES(?1,?1,x'00','0.1,0.1,0.2,0.2',?2,0.9,'m','p','r')",
            fileid_sqlite::params![id, blob],
        )
        .unwrap();
    }

    #[test]
    fn a_second_pass_keeps_person_ids_and_rewrites_no_face() {
        let conn = crate::db::test_support::memory_db();
        for id in 1..=6 {
            add_face(&conn, id, 0, 0.05);
        }
        for id in 7..=12 {
            add_face(&conn, id, 1, 0.05);
        }
        conn.execute_batch(
            "CREATE TEMP TABLE face_writes(face INTEGER);
             CREATE TEMP TRIGGER count_face_writes AFTER UPDATE OF person_id ON face_prints BEGIN INSERT INTO face_writes VALUES(new.id); END;",
        )
        .unwrap();
        let db = crate::util::sync::Mutex::new(conn);
        let owners = |db: &crate::util::sync::Mutex<fileid_sqlite::Connection>| -> Vec<(i64, Option<i64>)> {
            let conn = db.lock();
            let mut statement = conn.prepare("SELECT id, person_id FROM face_prints ORDER BY id").unwrap();
            statement.query_map([], |row| Ok((row.get(0)?, row.get(1)?))).unwrap().flatten().collect()
        };
        let writes = |db: &crate::util::sync::Mutex<fileid_sqlite::Connection>| -> i64 {
            let conn = db.lock();
            let count = conn.query_row("SELECT COUNT(*) FROM face_writes", [], |row| row.get(0)).unwrap();
            conn.execute("DELETE FROM face_writes", []).unwrap();
            count
        };

        let first = run_portable(&db).unwrap();
        assert_eq!((first.person_count, first.face_count, first.unmatched_faces), (2, 12, 0));
        let before = owners(&db);
        assert!(before.iter().all(|(_, person)| person.is_some()));
        assert_eq!(writes(&db), 12);

        let second = run_portable(&db).unwrap();
        assert_eq!((second.person_count, second.face_count, second.unmatched_faces), (2, 12, 0));
        assert_eq!(owners(&db), before, "people keep their ids across passes");
        assert_eq!(writes(&db), 0, "an unchanged pass rewrites no face");

        db.lock().execute("UPDATE persons SET name='Ann' WHERE id=?1", [before[0].1]).unwrap();
        add_face(&db.lock(), 13, 0, 0.05);
        let third = run_portable(&db).unwrap();
        assert_eq!(third.person_count, 2);
        let after = owners(&db);
        assert_eq!(after[..12], before[..], "existing faces keep their person");
        let name: Option<String> = db.lock().query_row("SELECT name FROM persons WHERE id=?1", [before[0].1], |row| row.get(0)).unwrap();
        assert_eq!(name.as_deref(), Some("Ann"));
        assert!(writes(&db) <= 1, "only the new face can be written");
    }

    #[fileid_rt::test]
    async fn a_cancelled_pass_is_not_reported_as_a_failure() {
        let kind = |event: IpcEvent| match event.payload {
            EventPayload::Error(Wrap { inner }) => inner.kind,
            _ => panic!("expected an error event"),
        };
        let task = fileid_rt::spawn(std::future::pending::<()>());
        task.abort();
        assert_eq!(kind(task_did_not_complete(&task.await.unwrap_err())), "face_clustering_cancelled");
        let panicked = fileid_rt::spawn(async { panic!("boom") }).await.unwrap_err();
        assert_eq!(kind(task_did_not_complete(&panicked)), "face_clustering_failed");
    }

    #[test]
    fn person_count_matches_the_people_page() {
        let conn = crate::db::test_support::memory_db();
        for id in 1..=6 {
            add_face(&conn, id, 0, 0.05);
        }
        for id in 7..=12 {
            add_face(&conn, id, 1, 0.05);
        }
        let db = crate::util::sync::Mutex::new(conn);
        let first = run_portable(&db).unwrap();
        assert_eq!(first.person_count, 2);
        db.lock().execute("UPDATE files SET failed=1 WHERE id<=6", []).unwrap();
        let second = run_portable(&db).unwrap();
        let shown = crate::read::people::active_people(&db.lock(), None).unwrap().len();
        assert_eq!(second.person_count as usize, shown);
        assert_eq!(second.person_count, 1);
    }

    struct XorShift(u64);

    impl XorShift {
        fn next(&mut self) -> u64 {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            self.0
        }

        fn unit(&mut self) -> f32 {
            (self.next() >> 40) as f32 / (1u64 << 24) as f32 * 2.0 - 1.0
        }
    }

    /// (path, box, vector, quality): four people, look-alike faces between them, a byte-identical copy of the best
    /// face, and photos holding two faces.
    fn mixed_faces() -> Vec<(String, String, Vec<f32>, f64)> {
        let mut rng = XorShift(0x2545_F491_4F6C_DD1D);
        let normalized = |v: Vec<f32>| {
            let norm = v.iter().map(|x| x * x).sum::<f32>().sqrt();
            v.into_iter().map(|x| x / norm).collect::<Vec<f32>>()
        };
        let people: Vec<Vec<f32>> = (0..4).map(|_| normalized((0..128).map(|_| rng.unit()).collect())).collect();
        let mut faces = Vec::new();
        for (person, base) in people.iter().enumerate() {
            for shot in 0..7 {
                let noise = if shot < 4 { 0.035 } else { 0.07 };
                let vector = normalized(base.iter().map(|x| x + noise * rng.unit()).collect());
                let quality = 0.6 + f64::from((person * 7 + shot) as u32 % 5) * 0.07;
                faces.push((format!("/event/p{person}_{shot}.jpg"), "0.1,0.1,0.2,0.2".to_string(), vector, quality));
            }
        }
        for (person, base) in people.iter().enumerate() {
            for shot in 0..3 {
                let vector = normalized(base.iter().map(|x| x + 0.19 * rng.unit()).collect());
                faces.push((format!("/event/far{person}_{shot}.jpg"), "0.3,0.3,0.1,0.1".to_string(), vector, 0.75));
            }
        }
        for (a, b, weight) in [(0, 1, 0.62f32), (2, 3, 0.64), (0, 2, 0.66), (1, 3, 0.61)] {
            let vector = normalized(people[a].iter().zip(&people[b]).map(|(x, y)| weight * x + (1.0 - weight) * y + 0.02 * rng.unit()).collect());
            faces.push((format!("/event/mix_{a}{b}.jpg"), "0.4,0.1,0.2,0.2".to_string(), vector, 0.7));
        }
        let best = faces[0].2.clone();
        faces[0].3 = 0.99;
        faces.push(("/backup/p0_0.jpg".to_string(), "0.1,0.1,0.2,0.2".to_string(), best, 0.99));
        for (index, person) in [(1usize, 2usize), (2, 3)] {
            let vector = normalized(people[person].iter().map(|x| x + 0.04 * rng.unit()).collect());
            faces.push((format!("/event/p{index}_0.jpg"), "0.6,0.5,0.1,0.1".to_string(), vector, 0.8));
        }
        faces
    }

    fn people_with_ids_in(order: &[usize], faces: &[(String, String, Vec<f32>, f64)]) -> Vec<String> {
        let conn = crate::db::test_support::memory_db();
        let mut file_ids: HashMap<&str, i64> = HashMap::new();
        for (face_id, &index) in (1..).zip(order) {
            let (path, bbox, vector, quality) = &faces[index];
            let next = file_ids.len() as i64 + 1;
            let file_id = *file_ids.entry(path.as_str()).or_insert_with(|| {
                conn.execute(
                    "INSERT INTO files(id,path_text,path_hash,size_bytes,modified_at,scanned_at,kind,extension) VALUES(?1,?2,?1,1,1,0,'image','jpg')",
                    fileid_sqlite::params![next, path],
                )
                .unwrap();
                conn.execute("INSERT INTO catalog_revisions(file_id,revision,processing_version,updated_at) VALUES(?1,'r','p',0)", [next]).unwrap();
                next
            });
            let blob: Vec<u8> = vector.iter().flat_map(|v| v.to_le_bytes()).collect();
            conn.execute(
                "INSERT INTO face_prints(id,file_id,print_data,bbox,arcface_embedding,face_quality,embedding_model,processing_version,source_revision) \
                 VALUES(?1,?2,x'00',?3,?4,?5,'m','p','r')",
                fileid_sqlite::params![face_id, file_id, bbox, blob, quality],
            )
            .unwrap();
        }
        let db = crate::util::sync::Mutex::new(conn);
        run_portable(&db).unwrap();
        let conn = db.lock();
        let key: HashMap<i64, String> = conn
            .prepare("SELECT fp.id, f.path_text || '#' || fp.bbox FROM face_prints fp JOIN files f ON f.id = fp.file_id")
            .unwrap()
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
            .unwrap()
            .collect::<fileid_sqlite::Result<_>>()
            .unwrap();
        let mut members: std::collections::BTreeMap<i64, Vec<String>> = std::collections::BTreeMap::new();
        let mut unassigned = Vec::new();
        for (face_id, person) in conn
            .prepare("SELECT id, person_id FROM face_prints")
            .unwrap()
            .query_map([], |row| Ok((row.get::<_, i64>(0)?, row.get::<_, Option<i64>>(1)?)))
            .unwrap()
            .flatten()
        {
            match person {
                Some(person) => members.entry(person).or_default().push(key[&face_id].clone()),
                None => unassigned.push(key[&face_id].clone()),
            }
        }
        unassigned.sort();
        let mut out: Vec<String> = conn
            .prepare("SELECT id, representative_face_id, file_count, centroid, anchor_radius FROM persons ORDER BY id")
            .unwrap()
            .query_map([], |row| {
                Ok((row.get::<_, i64>(0)?, row.get::<_, i64>(1)?, row.get::<_, i64>(2)?, row.get::<_, Vec<u8>>(3)?, row.get::<_, f64>(4)?))
            })
            .unwrap()
            .flatten()
            .map(|(person, representative, files, centroid, radius)| {
                let mut faces = members.remove(&person).unwrap_or_default();
                faces.sort();
                format!("{person} rep={} files={files} radius={} centroid={centroid:?} :: {faces:?}", key[&representative], radius.to_bits())
            })
            .collect();
        out.push(format!("unassigned :: {unassigned:?}"));
        out
    }

    #[test]
    fn people_do_not_depend_on_the_order_faces_got_their_ids() {
        let faces = mixed_faces();
        let forward: Vec<usize> = (0..faces.len()).collect();
        let expected = people_with_ids_in(&forward, &faces);
        assert!(expected.len() >= 4, "the fixture forms several people: {expected:#?}");
        assert!(expected.iter().any(|person| person.contains("rep=/backup/p0_0.jpg") || person.contains("rep=/event/p0_0.jpg")));
        let mut orders = vec![forward.iter().rev().copied().collect::<Vec<_>>()];
        let mut rng = XorShift(0x9E37_79B9_7F4A_7C15);
        for _ in 0..8 {
            let mut order = forward.clone();
            for index in (1..order.len()).rev() {
                order.swap(index, (rng.next() % (index as u64 + 1)) as usize);
            }
            orders.push(order);
        }
        for order in orders {
            assert_eq!(people_with_ids_in(&order, &faces), expected, "id order {order:?}");
        }
    }
}
