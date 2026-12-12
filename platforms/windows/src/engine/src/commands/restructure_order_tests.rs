use super::*;

/// (relative path, kind, capture time, CLIP vector): copies with one name in two dump folders, a burst sharing one
/// capture time, undated photos and documents whose destinations collide, and two look-alike sets for the image pass.
fn library() -> Vec<(String, &'static str, Option<f64>, Option<Vec<f32>>)> {
    let day = 1_790_000_000.0;
    let clip = |axis: usize, tilt: f32| {
        let mut v = vec![0.0f32; 16];
        v[axis] = 1.0;
        v[8 + axis] = tilt;
        let norm = v.iter().map(|x| x * x).sum::<f32>().sqrt();
        Some(v.into_iter().map(|x| x / norm).collect())
    };
    let mut files = Vec::new();
    for folder in ["Downloads", "Desktop", "New Folder"] {
        for shot in 0..4 {
            files.push((format!("{folder}/IMG_000{shot}.jpg"), "image", Some(day + f64::from(shot) * 60.0), clip(0, 0.1 * f64::from(shot) as f32)));
        }
        files.push((format!("{folder}/burst.jpg"), "image", Some(day + 900.0), clip(1, 0.2)));
        files.push((format!("{folder}/old.jpg"), "image", None, clip(1, 0.3)));
        files.push((format!("{folder}/notes.pdf"), "pdf", Some(day), None));
        files.push((format!("{folder}/scan.pdf"), "pdf", None, None));
    }
    for shot in 0..6 {
        files.push((format!("Inbox/B{shot}.jpg"), "image", Some(day + 900.0), clip(1, 0.05 * f64::from(shot) as f32)));
    }
    files
}

fn catalog(order: &[usize], root: &Path) -> std::sync::Arc<crate::util::sync::Mutex<fileid_sqlite::Connection>> {
    let conn = crate::db::test_support::memory_db();
    let files = library();
    for (id, &index) in (1..).zip(order) {
        let (relative, kind, time, clip) = &files[index];
        let path = root.join(relative);
        let extension = path.extension().unwrap().to_string_lossy().into_owned();
        conn.execute(
            "INSERT INTO files(id, path_text, path_hash, size_bytes, created_at, modified_at, scanned_at, kind, extension)
             VALUES (?1, ?2, ?1, 1000, ?3, ?4, 0, ?5, ?6)",
            fileid_sqlite::params![id, path.to_string_lossy(), time, time.unwrap_or(0.0), kind, extension],
        )
        .unwrap();
        if let Some(clip) = clip {
            let blob: Vec<u8> = clip.iter().flat_map(|v| v.to_le_bytes()).collect();
            conn.execute("INSERT INTO clip_embeddings(file_id, embedding, model) VALUES (?1, ?2, 'clip')", fileid_sqlite::params![id, blob])
                .unwrap();
        }
    }
    std::sync::Arc::new(crate::util::sync::Mutex::new(conn))
}

fn moves(plan: &[IpcMove], root: &Path) -> Vec<String> {
    let relative = |path: &str| Path::new(path).strip_prefix(root).unwrap().to_string_lossy().into_owned();
    plan.iter()
        .map(|m| {
            format!("{} -> {} [{}|{}|{:?}] {:?}", relative(&m.source), relative(&m.destination), m.category, m.confidence, m.tier, m.reason)
        })
        .collect()
}

fn orders(count: usize) -> Vec<Vec<usize>> {
    let forward: Vec<usize> = (0..count).collect();
    let mut orders = vec![forward.clone(), forward.iter().rev().copied().collect()];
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
    orders
}

fn temp_root(name: &str) -> PathBuf {
    let root = std::env::temp_dir().join(format!("fileid-{name}-{}", crate::util::uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&root).unwrap();
    root.canonicalize().unwrap()
}

#[fileid_rt::test]
async fn the_plan_does_not_depend_on_the_order_files_got_their_ids() {
    let root = temp_root("plan-order");
    let mut plans = Vec::new();
    for order in orders(library().len()) {
        let (sink, mut events) = Sink::channel_for_test(8);
        let payload = ipc::PlanRestructurePayload { library_root: root.to_string_lossy().into_owned(), supports_paged_plans: false };
        handle_plan_restructure(sink, catalog(&order, &root), payload, std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false))).await;
        let plan = loop {
            match events.recv().await.expect("plan event").payload {
                EventPayload::RestructurePlan(plan) => break plan.inner,
                EventPayload::Error(err) => panic!("planning failed: {}", err.inner.message),
                _ => {}
            }
        };
        plans.push((order, moves(&plan.moves, &root)));
    }
    let _ = std::fs::remove_dir_all(&root);
    let expected = &plans[0].1;
    assert!(expected.iter().any(|m| m.contains(" (2).")), "the fixture has colliding destinations: {expected:#?}");
    for (order, plan) in &plans[1..] {
        assert_eq!(plan, expected, "id order {order:?}");
    }
}

#[test]
fn the_large_library_plan_does_not_depend_on_the_order_files_got_their_ids() {
    let root = temp_root("large-plan-order");
    let mut plans = Vec::new();
    for order in orders(library().len()) {
        let plan = plan_large_library_in(&catalog(&order, &root), &root.to_string_lossy(), &root.join(".plans")).unwrap();
        plans.push((order, moves(&plan.moves, &root)));
    }
    let _ = std::fs::remove_dir_all(&root);
    let expected = &plans[0].1;
    assert!(expected.iter().any(|m| m.contains(" (2).")), "the fixture has colliding destinations: {expected:#?}");
    for (order, plan) in &plans[1..] {
        assert_eq!(plan, expected, "id order {order:?}");
    }
}
