use super::*;

fn blob(first: f32, second: f32) -> Vec<u8> {
    let mut vector = vec![0.0_f32; DIMENSION];
    vector[0] = first;
    vector[1] = second;
    vector.into_iter().flat_map(f32::to_le_bytes).collect()
}

fn file(conn: &Connection, id: i64, path: &str, time: f64, camera: Option<&str>, vector: (f32, f32)) {
    let kind = if path.rsplit('.').next() == Some("mov") { "video" } else { "image" };
    conn.execute(
        "INSERT INTO files(id,path_text,path_hash,size_bytes,created_at,modified_at,scanned_at,kind,extension,camera_model,content_hash) VALUES(?1,?2,?1,100,?3,10,0,?4,'x',?5,?6)",
        params![id, path, time, kind, camera, vec![id as u8]],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO clip_embeddings(file_id,embedding,model) VALUES(?1,?2,?3)",
        params![id, blob(vector.0, vector.1), model()],
    )
    .unwrap();
}

fn request(action: &str) -> CatalogRequest {
    fileid_json::from_value(fileid_json::json!({"requestID": "r", "action": action})).unwrap()
}

fn rerun(conn: &mut Connection) {
    enqueue(conn, &request("enqueueTakeGrouping")).unwrap();
    run_blocking(conn).unwrap();
}

fn stored(conn: &Connection) -> Vec<(String, String, String)> {
    let mut statement =
        conn.prepare("SELECT relation,file_ids_json,evidence_json FROM take_proposals ORDER BY file_ids_json").unwrap();
    statement
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
        .unwrap()
        .collect::<fileid_sqlite::Result<_>>()
        .unwrap()
}

fn library(conn: &Connection) {
    file(conn, 1, "/shoot/a1.jpg", 1000.0, Some("Phone A"), (1.0, 0.0));
    file(conn, 2, "/shoot/a2.jpg", 1030.0, Some("Phone A"), (0.96, 0.28));
    file(conn, 3, "/shoot/a3.jpg", 1060.0, Some("Phone A"), (0.0, 1.0));
    file(conn, 4, "/party/b1.jpg", 9000.0, Some("Phone A"), (1.0, 0.0));
    file(conn, 5, "/party/b2.jpg", 9001.0, Some("Camera B"), (0.96, 0.28));
    file(conn, 6, "/walk/c1.jpg", 20000.0, None, (1.0, 0.0));
    file(conn, 7, "/walk/c2.jpg", 20040.0, Some("Phone A"), (0.96, 0.28));
}

#[test]
fn groups_need_similar_content_and_name_the_relation() {
    let mut conn = crate::db::test_support::memory_db();
    library(&conn);
    rerun(&mut conn);
    assert_eq!(
        stored(&conn),
        vec![
            ("repeatedAttempts".into(), "[1,2]".into(), r#"["captureSession","visualSimilarity","sameCamera"]"#.into()),
            ("alternateViews".into(), "[4,5]".into(), r#"["captureSession","visualSimilarity","simultaneousCameras"]"#.into()),
            ("uncertain".into(), "[6,7]".into(), r#"["captureSession","visualSimilarity","cameraDetailsMissing"]"#.into()),
        ]
    );
    let job: (String, f64) =
        conn.query_row("SELECT state,progress FROM catalog_jobs WHERE id=?1", [JOB_ID], |r| Ok((r.get(0)?, r.get(1)?))).unwrap();
    assert_eq!(job, ("completed".into(), 1.0));
    let events: i64 = conn.query_row("SELECT COUNT(*) FROM catalog_events", [], |r| r.get(0)).unwrap();
    assert_eq!(events, 0);
    let response = proposals(&conn, &request("takeGroupProposals")).unwrap();
    let groups = response.take_groups.unwrap();
    assert_eq!(groups.len(), 3);
    assert!(groups.iter().all(|g| g.status == "open" && g.kind == "photos"));
    assert_eq!(response.jobs.len(), 1);
}

#[test]
fn reruns_are_idempotent_and_only_touch_changed_sessions() {
    let mut conn = crate::db::test_support::memory_db();
    library(&conn);
    rerun(&mut conn);
    let before: Vec<(String, f64)> = conn
        .prepare("SELECT group_key,proposed_at FROM take_proposals ORDER BY group_key")
        .unwrap()
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
        .unwrap()
        .collect::<fileid_sqlite::Result<_>>()
        .unwrap();
    std::thread::sleep(std::time::Duration::from_millis(5));
    rerun(&mut conn);
    let after: Vec<(String, f64)> = conn
        .prepare("SELECT group_key,proposed_at FROM take_proposals ORDER BY group_key")
        .unwrap()
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
        .unwrap()
        .collect::<fileid_sqlite::Result<_>>()
        .unwrap();
    assert_eq!(before, after);
    file(&conn, 8, "/shoot/a4.jpg", 1090.0, Some("Phone A"), (0.98, 0.2));
    conn.execute("DELETE FROM files WHERE id=6", []).unwrap();
    rerun(&mut conn);
    let rows = stored(&conn);
    assert_eq!(rows.iter().map(|r| r.1.as_str()).collect::<Vec<_>>(), vec!["[1,2,8]", "[4,5]"]);
    let party: f64 = conn.query_row("SELECT proposed_at FROM take_proposals WHERE file_ids_json='[4,5]'", [], |r| r.get(0)).unwrap();
    assert!(before.iter().any(|(_, at)| at.to_bits() == party.to_bits()));
    let tracked: i64 = conn.query_row("SELECT COUNT(*) FROM take_proposal_files", [], |r| r.get(0)).unwrap();
    assert_eq!(tracked, 7);
}

#[test]
fn user_choices_events_and_people_are_respected() {
    let mut conn = crate::db::test_support::memory_db();
    library(&conn);
    file(&conn, 9, "/game/d1.jpg", 40000.0, Some("Phone A"), (1.0, 0.0));
    file(&conn, 10, "/game/d2.jpg", 40020.0, Some("Phone A"), (1.0, 0.0));
    file(&conn, 11, "/game/d3.jpg", 40040.0, Some("Phone A"), (0.87, 0.493));
    file(&conn, 12, "/game/d4.jpg", 40060.0, Some("Phone A"), (0.87, 0.493));
    conn.execute("INSERT INTO persons(id,first_name,created_at) VALUES(1,'Sam',0),(2,'Alex',0),(3,'Person 7',0)", []).unwrap();
    for (id, file, person) in [(1, 9, 1), (2, 10, 2), (3, 11, 1), (4, 12, 3)] {
        conn.execute(
            "INSERT INTO catalog_observations(id,file_id,person_id,source_revision,model_version,confidence,user_edited) VALUES(?1,?2,?3,?4,'user',1,1)",
            params![format!("o{id}"), file, person, revision(100, Some(10.0))],
        )
        .unwrap();
    }
    conn.execute("INSERT INTO catalog_events(id,title,user_edited) VALUES('e','Saved',1)", []).unwrap();
    conn.execute("INSERT INTO catalog_event_files(event_id,file_id) VALUES('e',6)", []).unwrap();
    rerun(&mut conn);
    let rows = stored(&conn);
    assert_eq!(rows.iter().map(|r| r.1.as_str()).collect::<Vec<_>>(), vec!["[1,2]", "[4,5]", "[9,11]"]);
    assert!(rows[2].2.contains("sharedSubject"));
    let key = auto::key(&[1, 2]);
    let decision: crate::ipc::CatalogTakeDecision = fileid_json::from_value(
        fileid_json::json!({"groupKey": key, "decision": "keepAll", "fileIDs": [1, 2]}),
    )
    .unwrap();
    auto::decide(&conn, &decision).unwrap();
    let skip: crate::ipc::CatalogTakeDecision = fileid_json::from_value(
        fileid_json::json!({"groupKey": auto::key(&[4, 5]), "decision": "skip", "fileIDs": [4, 5]}),
    )
    .unwrap();
    auto::decide(&conn, &skip).unwrap();
    rerun(&mut conn);
    let groups = proposals(&conn, &request("takeGroupProposals")).unwrap().take_groups.unwrap();
    assert_eq!(groups.len(), 2);
    assert_eq!(groups.last().unwrap().status, "skipped");
    assert_eq!(groups.last().unwrap().relation.as_deref(), Some("alternateViews"));
    let decisions: i64 = conn.query_row("SELECT COUNT(*) FROM take_group_decisions", [], |r| r.get(0)).unwrap();
    assert_eq!(decisions, 2);
    conn.execute("INSERT INTO catalog_event_files(event_id,file_id) VALUES('e',9)", []).unwrap();
    let groups = proposals(&conn, &request("takeGroupProposals")).unwrap().take_groups.unwrap();
    assert_eq!(groups.len(), 1);
}

#[test]
fn interrupted_jobs_pause_and_resume_without_redoing_sessions() {
    let mut conn = crate::db::test_support::memory_db();
    library(&conn);
    enqueue(&conn, &request("enqueueTakeGrouping")).unwrap();
    conn.execute("UPDATE catalog_jobs SET state='running' WHERE id=?1", [JOB_ID]).unwrap();
    let plan = plan(&conn).unwrap();
    process(&mut conn, &plan.dirty[0], 1, plan.dirty.len()).unwrap();
    recover(&conn).unwrap();
    let state: String = conn.query_row("SELECT state FROM catalog_jobs WHERE id=?1", [JOB_ID], |r| r.get(0)).unwrap();
    assert_eq!(state, "paused");
    assert!(process(&mut conn, &plan.dirty[1], 2, plan.dirty.len()).unwrap_err().is::<Interrupted>());
    assert_eq!(super::plan(&conn).unwrap().dirty.len(), plan.dirty.len() - 1);
    enqueue(&conn, &request("enqueueTakeGrouping")).unwrap();
    run_blocking(&mut conn).unwrap();
    assert_eq!(stored(&conn).len(), 3);
    assert!(super::plan(&conn).unwrap().dirty.is_empty());
}

#[test]
fn large_files_with_one_sampled_hash_stay_two_tries_while_small_copies_collapse() {
    let mut conn = crate::db::test_support::memory_db();
    let big = (crate::util::content_hash::FULL_HASH_MAX_BYTES + 1) as i64;
    file(&conn, 1, "/shoot/a1.jpg", 1000.0, Some("Phone A"), (1.0, 0.0));
    file(&conn, 2, "/shoot/a2.jpg", 1030.0, Some("Phone A"), (0.96, 0.28));
    file(&conn, 3, "/shoot/a3.jpg", 1060.0, Some("Phone A"), (0.96, 0.28));
    file(&conn, 4, "/shoot/a4.jpg", 1090.0, Some("Phone A"), (0.96, 0.28));
    conn.execute("UPDATE files SET size_bytes=?1, content_hash=x'aa' WHERE id IN (1,2)", [big]).unwrap();
    conn.execute("UPDATE files SET content_hash=x'bb' WHERE id IN (3,4)", []).unwrap();
    for (id, vector) in [(1, (1.0, 0.0)), (2, (0.96, 0.28)), (3, (0.96, 0.28)), (4, (0.96, 0.28))] {
        conn.execute(
            "INSERT OR REPLACE INTO clip_embeddings(file_id,embedding,model) VALUES(?1,?2,?3)",
            params![id, blob(vector.0, vector.1), model()],
        )
        .unwrap();
    }
    rerun(&mut conn);
    let ids: Vec<String> = stored(&conn).into_iter().map(|row| row.1).collect();
    assert_eq!(ids, vec!["[1,2,3]".to_string()]);
}

#[test]
fn only_a_finished_job_may_start_again_after_a_scan() {
    let conn = crate::db::test_support::memory_db();
    assert!(may_start_after_scan(&conn).unwrap());
    for (state, allowed) in
        [("queued", false), ("running", false), ("paused", false), ("completed", true), ("cancelled", true), ("failed", true)]
    {
        conn.execute("DELETE FROM catalog_jobs", []).unwrap();
        queue_job(&conn).unwrap();
        conn.execute("UPDATE catalog_jobs SET state=?1", [state]).unwrap();
        assert_eq!(may_start_after_scan(&conn).unwrap(), allowed, "{state}");
    }
}

#[test]
fn another_catalog_job_that_is_running_or_queued_counts_as_busy() {
    let conn = crate::db::test_support::memory_db();
    assert!(!other_catalog_job_active(&conn).unwrap());
    queue_job(&conn).unwrap();
    assert!(!other_catalog_job_active(&conn).unwrap());
    conn.execute(
        "INSERT INTO catalog_jobs(id,kind,file_ids_json,recipe_json,state,priority,created_at,updated_at) VALUES('t','timelineSample','[]','{}','running',0,0,0)",
        [],
    )
    .unwrap();
    assert!(other_catalog_job_active(&conn).unwrap());
    conn.execute("UPDATE catalog_jobs SET state='completed' WHERE id='t'", []).unwrap();
    assert!(!other_catalog_job_active(&conn).unwrap());
}

#[fileid_rt::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_job_starts_by_itself_once_everything_else_is_idle() {
    let database = Arc::new(Mutex::new(crate::db::test_support::memory_db()));
    let (sink, _events) = Sink::channel_for_test(64);
    let busy = Arc::new(AtomicBool::new(true));
    let probe = {
        let busy = busy.clone();
        Arc::new(move || busy.load(Ordering::Acquire)) as Arc<dyn Fn() -> bool + Send + Sync>
    };

    let waiting = start_after_scan_with(sink.clone(), database.clone(), probe.clone(), Duration::from_millis(10), 5).unwrap();
    assert!(start_after_scan_with(sink.clone(), database.clone(), probe.clone(), Duration::from_millis(10), 5).is_none());
    waiting.await.unwrap();
    assert_eq!(database.lock().query_row("SELECT COUNT(*) FROM catalog_jobs", [], |r| r.get::<_, i64>(0)).unwrap(), 0);

    busy.store(false, Ordering::Release);
    start_after_scan_with(sink.clone(), database.clone(), probe.clone(), Duration::from_millis(10), 5).unwrap().await.unwrap();
    let mut state = String::new();
    for _ in 0..200 {
        state = database.lock().query_row("SELECT state FROM catalog_jobs WHERE id=?1", [JOB_ID], |r| r.get(0)).unwrap_or_default();
        if state == "completed" {
            break;
        }
        fileid_rt::time::sleep(Duration::from_millis(25)).await;
    }
    assert_eq!(state, "completed");

    database.lock().execute("UPDATE catalog_jobs SET state='paused'", []).unwrap();
    start_after_scan_with(sink, database.clone(), probe, Duration::from_millis(10), 5).unwrap().await.unwrap();
    fileid_rt::time::sleep(Duration::from_millis(100)).await;
    let state: String = database.lock().query_row("SELECT state FROM catalog_jobs", [], |r| r.get(0)).unwrap();
    assert_eq!(state, "paused");
}

fn page_request(action: &str, offset: i64, limit: usize) -> CatalogRequest {
    fileid_json::from_value(fileid_json::json!({"requestID": "r", "action": action, "offset": offset, "limit": limit})).unwrap()
}

fn keys(response: CatalogResponse) -> Vec<String> {
    response.take_groups.unwrap().into_iter().map(|g| g.group_key).collect()
}

#[test]
fn proposal_pages_walk_the_whole_ranked_list_without_overlap() {
    let mut conn = crate::db::test_support::memory_db();
    library(&conn);
    rerun(&mut conn);
    let all = keys(proposals(&conn, &request("takeGroupProposals")).unwrap());
    assert_eq!(all.len(), 3);
    let mut paged = Vec::new();
    for offset in 0..4 {
        paged.extend(keys(proposals(&conn, &page_request("takeGroupProposals", offset, 1)).unwrap()));
    }
    assert_eq!(paged, all);
}

#[test]
fn a_negative_offset_is_refused() {
    let conn = crate::db::test_support::memory_db();
    assert!(proposals(&conn, &page_request("takeGroupProposals", -1, 10)).is_err());
}

type Shot = (&'static str, f64, Option<&'static str>, (f32, f32), u8);

fn tied_library() -> Vec<Shot> {
    let (a, b) = (20f32.to_radians(), 40f32.to_radians());
    vec![
        ("/shoot/x.jpg", 1000.0, Some("Phone A"), (1.0, 0.0), 1),
        ("/shoot/y.jpg", 1000.0, Some("Phone A"), (a.cos(), a.sin()), 2),
        ("/shoot/z.jpg", 1000.0, Some("Phone A"), (b.cos(), b.sin()), 3),
        ("/shoot/p1.jpg", 5000.0, Some("Phone A"), (1.0, 0.0), 4),
        ("/backup/p1.jpg", 5000.0, Some("Phone A"), (1.0, 0.0), 4),
        ("/shoot/p2.jpg", 5010.0, Some("Phone A"), (0.96, 0.28), 5),
        ("/cam1/IMG_1.jpg", 9000.0, Some("Camera A"), (1.0, 0.0), 6),
        ("/cam2/IMG_1.jpg", 9000.0, Some("Camera B"), (1.0, 0.0), 7),
        ("/cam1/IMG_2.jpg", 9030.0, Some("Camera A"), (0.98, 0.2), 8),
        ("/raw/DSC1.ARW", 20000.0, Some("Camera A"), (1.0, 0.0), 9),
        ("/raw/DSC1.JPG", 20000.0, Some("Camera A"), (1.0, 0.0), 10),
        ("/raw/DSC2.JPG", 20000.0, Some("Camera A"), (0.95, 0.31), 11),
    ]
}

fn grouped_in_id_order(order: &[usize]) -> Vec<(String, Vec<String>, String, u64, u64)> {
    let shots = tied_library();
    let mut conn = crate::db::test_support::memory_db();
    for (position, &index) in order.iter().enumerate() {
        let (path, time, camera, vector, content) = shots[index];
        let id = position as i64 + 1;
        conn.execute(
            "INSERT INTO files(id,path_text,path_hash,size_bytes,created_at,modified_at,scanned_at,kind,extension,camera_model,content_hash) VALUES(?1,?2,?1,100,?3,10,0,'image','x',?4,?5)",
            params![id, path, time, camera, vec![content]],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO clip_embeddings(file_id,embedding,model) VALUES(?1,?2,?3)",
            params![id, blob(vector.0, vector.1), model()],
        )
        .unwrap();
    }
    rerun(&mut conn);
    let paths: HashMap<i64, String> = conn
        .prepare("SELECT id,path_text FROM files")
        .unwrap()
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
        .unwrap()
        .collect::<fileid_sqlite::Result<_>>()
        .unwrap();
    let mut rows: Vec<(String, Vec<String>, String, u64, u64)> = conn
        .prepare("SELECT relation,file_ids_json,evidence_json,similarity,captured_at FROM take_proposals")
        .unwrap()
        .query_map([], |r| Ok((r.get(0)?, r.get::<_, String>(1)?, r.get(2)?, r.get::<_, f64>(3)?, r.get::<_, f64>(4)?)))
        .unwrap()
        .map(|row| {
            let (relation, ids, evidence, similarity, captured_at) = row.unwrap();
            let mut members: Vec<String> =
                fileid_json::from_str::<Vec<i64>>(&ids).unwrap().iter().map(|id| paths[id].clone()).collect();
            members.sort();
            (relation, members, evidence, similarity.to_bits(), captured_at.to_bits())
        })
        .collect();
    rows.sort();
    let shots = proposals(&conn, &request("takeGroupProposals")).unwrap().take_groups.unwrap();
    for group in shots {
        let primaries: Vec<String> = group.shots.iter().map(|s| paths[&s.primary_file_id].clone()).collect();
        rows.push(("shots".into(), primaries, String::new(), 0, 0));
    }
    rows
}

#[test]
fn proposals_do_not_depend_on_the_order_files_got_their_ids() {
    let count = tied_library().len();
    let forward: Vec<usize> = (0..count).collect();
    let expected = grouped_in_id_order(&forward);
    let members: Vec<&[String]> = expected.iter().filter(|row| row.0 != "shots").map(|row| row.1.as_slice()).collect();
    assert_eq!(
        members,
        vec![
            &["/backup/p1.jpg".to_string(), "/shoot/p2.jpg".into()][..],
            &["/cam1/IMG_1.jpg".to_string(), "/cam1/IMG_2.jpg".into(), "/cam2/IMG_1.jpg".into()][..],
            &["/raw/DSC1.ARW".to_string(), "/raw/DSC1.JPG".into(), "/raw/DSC2.JPG".into()][..],
            &["/shoot/x.jpg".to_string(), "/shoot/y.jpg".into()][..],
        ]
    );
    assert!(expected.iter().any(|row| row.1.first().map(String::as_str) == Some("/cam1/IMG_1.jpg") && row.0 == "repeatedAttempts"));
    let mut orders = vec![forward.iter().rev().copied().collect::<Vec<_>>()];
    let mut state = 0x9E37_79B9_7F4A_7C15_u64;
    for _ in 0..8 {
        let mut order = forward.clone();
        for index in (1..order.len()).rev() {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            order.swap(index, (state % (index as u64 + 1)) as usize);
        }
        orders.push(order);
    }
    for order in orders {
        assert_eq!(grouped_in_id_order(&order), expected, "id order {order:?}");
    }
}
