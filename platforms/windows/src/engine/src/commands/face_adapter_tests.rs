use super::*;
use crate::db::test_support::{insert_file, memory_db};
use crate::pipeline::face_adapter::tests::synthetic;

const MODEL: &str = "sface";
const PROCESSING: &str = "p";

fn blob(vector: &[f32]) -> Vec<u8> {
    vector.iter().flat_map(|v| v.to_le_bytes()).collect()
}

fn catalog() -> Connection {
    let conn = memory_db();
    conn.execute_batch("PRAGMA foreign_keys=ON").unwrap();
    conn
}

fn person(conn: &Connection, id: i64, name: Option<&str>) {
    conn.execute("INSERT INTO persons(id,name,is_unknown,created_at,file_count) VALUES(?1,?2,0,0,0)", params![id, name]).unwrap();
}

fn face(conn: &Connection, id: i64, owner: Option<i64>, vector: &[f32], model: &str) {
    insert_file(conn, id, &format!("/photos/{id}.jpg"), "image");
    conn.execute(
        "INSERT INTO face_prints(id,file_id,person_id,print_data,bbox,arcface_embedding,face_quality,embedding_model,processing_version,source_revision) \
         VALUES(?1,?1,?2,X'00',?3,?4,0.9,?5,?6,'rev')",
        params![id, owner, format!("box{id}"), blob(vector), model, PROCESSING],
    )
    .unwrap();
}

fn named_library(identities: u32, faces_each: usize, seed: u64) -> Connection {
    let conn = catalog();
    let set = synthetic(identities, faces_each, seed);
    for identity in 0..identities {
        person(&conn, i64::from(identity) + 1, Some(&format!("Person {identity}")));
    }
    for (index, (vector, identity)) in set.faces.iter().zip(&set.group).enumerate() {
        face(&conn, index as i64 + 1, Some(i64::from(*identity) + 1), vector, MODEL);
    }
    conn
}

fn stored_rows(conn: &Connection) -> Vec<(String, usize, f64)> {
    let mut statement = conn.prepare("SELECT evidence, length(weights), trained_at FROM face_adapters").unwrap();
    statement.query_map([], |r| Ok((r.get(0)?, r.get::<_, i64>(1)? as usize, r.get(2)?))).unwrap().collect::<fileid_sqlite::Result<_>>().unwrap()
}

#[test]
fn only_one_and_true_switch_the_adapter_on() {
    assert!(flag("1") && flag(" true "));
    assert!(!flag("0") && !flag("") && !flag("yes"));
}

#[test]
fn people_with_the_same_name_are_one_identity_and_unnamed_people_are_left_out() {
    let conn = catalog();
    person(&conn, 1, Some("Alex"));
    person(&conn, 2, Some(" alex "));
    person(&conn, 3, None);
    let unit = |i: usize| (0..128).map(|d| if d == i { 1.0 } else { 0.0 }).collect::<Vec<f32>>();
    face(&conn, 1, Some(1), &unit(0), MODEL);
    face(&conn, 2, Some(2), &unit(1), MODEL);
    face(&conn, 3, Some(3), &unit(2), MODEL);
    let evidence = load_evidence(&conn, MODEL, PROCESSING, 0.0).unwrap();
    assert_eq!(evidence.set.faces.len(), 2);
    assert_eq!(evidence.set.group, vec![0, 0]);
}

#[test]
fn faces_the_user_accepted_count_for_an_unnamed_person() {
    let conn = catalog();
    person(&conn, 7, None);
    let unit = |i: usize| (0..128).map(|d| if d == i { 1.0 } else { 0.0 }).collect::<Vec<f32>>();
    face(&conn, 1, Some(7), &unit(0), MODEL);
    face(&conn, 2, Some(7), &unit(1), MODEL);
    conn.execute("INSERT INTO face_assignment_assessed(face_id,namespace,outcome,assessed_at) VALUES(1,'n','accepted',0)", []).unwrap();
    let evidence = load_evidence(&conn, MODEL, PROCESSING, 0.0).unwrap();
    assert_eq!(evidence.set.faces.len(), 1);
    assert_eq!(evidence.set.confirmed.values().filter(|c| **c).count(), 1);
}

#[test]
fn faces_from_another_embedder_or_below_quality_are_not_evidence() {
    let conn = catalog();
    person(&conn, 1, Some("Alex"));
    let unit = |i: usize| (0..128).map(|d| if d == i { 1.0 } else { 0.0 }).collect::<Vec<f32>>();
    face(&conn, 1, Some(1), &unit(0), MODEL);
    face(&conn, 2, Some(1), &unit(1), "other-model");
    assert_eq!(load_evidence(&conn, MODEL, PROCESSING, 0.0).unwrap().set.faces.len(), 1);
    assert_eq!(load_evidence(&conn, MODEL, PROCESSING, 0.95).unwrap().set.faces.len(), 0);
}

#[test]
fn a_not_the_same_person_verdict_becomes_a_negative_between_two_single_faces() {
    let conn = catalog();
    person(&conn, 1, None);
    let unit = |i: usize| (0..128).map(|d| if d == i { 1.0 } else { 0.0 }).collect::<Vec<f32>>();
    face(&conn, 1, Some(1), &unit(0), MODEL);
    face(&conn, 2, Some(1), &unit(1), MODEL);
    conn.execute(
        "INSERT INTO face_verifications(person_a,person_b,same_person,confidence,vlm_model,verified_at,face_a,face_b,file_a,bbox_a,file_b,bbox_b) \
         VALUES(1,2,0,1.0,'user',0,1,2,1,'box1',2,'box2')",
        [],
    )
    .unwrap();
    let evidence = load_evidence(&conn, MODEL, PROCESSING, 0.0).unwrap();
    assert_eq!(evidence.set.faces.len(), 2);
    assert_eq!(evidence.set.apart.len(), 1);
    assert!(evidence.set.confirmed.values().all(|confirmed| !confirmed));
}

#[test]
fn the_digest_changes_when_a_confirmation_is_added() {
    let conn = named_library(6, 4, 3);
    let before = load_evidence(&conn, MODEL, PROCESSING, 0.0).unwrap().digest;
    let again = load_evidence(&conn, MODEL, PROCESSING, 0.0).unwrap().digest;
    assert_eq!(before, again);
    person(&conn, 99, Some("New"));
    face(&conn, 999, Some(99), &synthetic(1, 1, 1).faces[0], MODEL);
    assert_ne!(before, load_evidence(&conn, MODEL, PROCESSING, 0.0).unwrap().digest);
}

#[test]
fn an_adapter_is_trained_once_stored_and_reused_until_the_evidence_changes() {
    let db = Mutex::new(named_library(30, 8, 5));
    let adapter = train_or_reuse(&db, MODEL, PROCESSING, 0.0).expect("thirty named people are enough");
    assert!(!adapter.is_identity());
    let first = stored_rows(&db.lock());
    assert_eq!(first.len(), 1);
    assert!(first[0].1 > 0);

    let reused = train_or_reuse(&db, MODEL, PROCESSING, 0.0).expect("reused");
    assert_eq!(reused, adapter);
    assert_eq!(stored_rows(&db.lock()), first);

    person(&db.lock(), 99, Some("New"));
    face(&db.lock(), 9999, Some(99), &synthetic(1, 1, 2).faces[0], MODEL);
    train_or_reuse(&db, MODEL, PROCESSING, 0.0);
    let second = stored_rows(&db.lock());
    assert_eq!(second.len(), 1);
    assert_ne!(second[0].0, first[0].0);
}

#[test]
fn too_little_evidence_stores_a_no_adapter_verdict_and_reuses_it() {
    let db = Mutex::new(named_library(3, 5, 9));
    assert!(train_or_reuse(&db, MODEL, PROCESSING, 0.0).is_none());
    let rows = stored_rows(&db.lock());
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].1, 0);
    assert!(train_or_reuse(&db, MODEL, PROCESSING, 0.0).is_none());
    assert_eq!(stored_rows(&db.lock()), rows);
}

#[test]
fn another_embedder_never_receives_this_embedders_adapter() {
    let db = Mutex::new(named_library(30, 8, 5));
    assert!(train_or_reuse(&db, MODEL, PROCESSING, 0.0).is_some());
    assert!(train_or_reuse(&db, "sface-2", PROCESSING, 0.0).is_none());
    let rows: i64 = db.lock().query_row("SELECT COUNT(*) FROM face_adapters", [], |r| r.get(0)).unwrap();
    assert_eq!(rows, 2);
}

#[test]
fn applying_no_adapter_returns_the_vectors_untouched() {
    let vectors = vec![vec![1.0, 0.0], vec![0.0, 1.0]];
    assert_eq!(adapt(None, vectors.clone()), vectors);
}

/// Reports the held-out evaluation on a labelled catalog copy (people named by identity), for example one written by
/// `shared/scripts/eval/face_embedder_eval.py --write-labelled-catalog`.
///   FILEID_ADAPTER_EVAL_DB=<catalog.sqlite> FILEID_ADAPTER_EVAL_MODEL=<model> FILEID_ADAPTER_EVAL_PROCESSING=<processing> \
///   cargo test --lib adapter_evaluation_on_a_labelled_catalog -- --ignored --nocapture
#[test]
#[ignore = "needs a labelled catalog copy"]
fn adapter_evaluation_on_a_labelled_catalog() {
    let path = std::env::var("FILEID_ADAPTER_EVAL_DB").expect("FILEID_ADAPTER_EVAL_DB");
    let model = std::env::var("FILEID_ADAPTER_EVAL_MODEL").expect("FILEID_ADAPTER_EVAL_MODEL");
    let processing = std::env::var("FILEID_ADAPTER_EVAL_PROCESSING").expect("FILEID_ADAPTER_EVAL_PROCESSING");
    let conn = Connection::open_with_flags(path, fileid_sqlite::OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap();
    let evidence = load_evidence(&conn, &model, &processing, 0.0).unwrap();
    let (validation, trained) = crate::pipeline::face_adapter::train_with_report(&evidence.set, &Config::default());
    println!("faces {} adopted {}", evidence.set.faces.len(), trained.is_some());
    for e in validation {
        println!(
            "threshold {:.2} precision {:.4} -> {:.4} recall {:.4} -> {:.4} separation {:.4} -> {:.4}",
            e.threshold, e.base.0, e.adapted.0, e.base.1, e.adapted.1, e.base_separation, e.adapted_separation
        );
    }
}
