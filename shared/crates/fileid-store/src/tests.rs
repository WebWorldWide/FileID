use super::*;
use std::sync::atomic::{AtomicUsize, Ordering};

struct Scratch(PathBuf);
impl Scratch {
    fn new() -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!(
            "fileid-store-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&dir).unwrap();
        Self(dir.join("library.fidb"))
    }
}
impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
        let _ = fs::remove_file(adjacent(&self.0, ".lock"));
        let _ = fs::remove_dir(self.0.parent().unwrap());
    }
}
fn row(id: i64) -> Record {
    Record {
        id,
        bytes: u64::MAX,
        failed: id % 2 == 0,
        path: format!("照片\n{id}.jpg"),
        kind: "image".into(),
        extension: "jpg".into(),
        tags: vec!["雪".into(), "blue".into(), "blue".into()],
    }
}

#[test]
fn unicode_order_intersection_and_duplicates() {
    let t = Scratch::new();
    let mut third = row(3);
    third.tags.remove(0);
    Database::create(&t.0, vec![third, row(2), row(1)]).unwrap();
    let db = Database::open(&t.0).unwrap();
    assert_eq!(db.get(2).unwrap().tags, ["blue", "雪"]);
    assert!(db.get(4).is_none());
    let mut q = Query {
        tags: vec!["雪", "blue"],
        kind: Some("image"),
        extension: Some("jpg"),
        contains: Some("照片"),
        failed_only: false,
    };
    assert_eq!(
        db.search(&q).iter().map(|r| r.id).collect::<Vec<_>>(),
        [1, 2]
    );
    q.failed_only = true;
    assert_eq!(db.search(&q), [db.get(2).unwrap()]);
    q.tags.push("Blue");
    assert!(db.search(&q).is_empty());
}

#[test]
fn atomic_update_old_reader_and_conflicts() {
    let t = Scratch::new();
    Database::create(&t.0, vec![row(1), row(2)]).unwrap();
    let old = Database::open(&t.0).unwrap();
    assert_eq!(
        Database::update(&t.0, 1, |rows| {
            rows.remove(&2);
            rows.get_mut(&1).unwrap().tags.clear();
            rows.insert(5, row(5));
            Ok(())
        })
        .unwrap(),
        2
    );
    let db = Database::open(&t.0).unwrap();
    let q = Query {
        tags: vec!["blue"],
        ..Default::default()
    };
    assert_eq!(old.search(&q).len(), 2);
    assert_eq!(db.search(&q), [db.get(5).unwrap()]);
    assert!(db.get(2).is_none());
    assert!(Database::update(&t.0, 1, |_| panic!()).is_err());
    assert!(
        Database::update(&t.0, 2, |r| {
            r.clear();
            Err(invalid("abort"))
        })
        .is_err()
    );
    assert!(
        Database::update(&t.0, 2, |r| {
            r.insert(4, row(3));
            Ok(())
        })
        .is_err()
    );
    assert_eq!(Database::open(&t.0).unwrap().records(), db.records());
}

#[test]
fn lock_contention_does_not_run_second_writer() {
    let t = Scratch::new();
    Database::create(&t.0, vec![]).unwrap();
    Database::update(&t.0, 1, |_| {
        assert!(Database::update(&t.0, 1, |_| panic!()).is_err());
        Ok(())
    })
    .unwrap();
}

#[test]
fn no_clobber_or_repair_on_corruption() {
    let t = Scratch::new();
    assert!(Database::create(&t.0, vec![row(9), row(9)]).is_err());
    assert!(!t.0.exists());
    Database::create(&t.0, vec![row(1)]).unwrap();
    assert_eq!(
        Database::create(&t.0, vec![]).unwrap_err().kind(),
        ErrorKind::AlreadyExists
    );
    let mut buf = fs::read(&t.0).unwrap();
    buf[25] ^= 1;
    fs::write(&t.0, &buf).unwrap();
    assert!(Database::open(&t.0).is_err());
    assert!(Database::update(&t.0, 1, |_| panic!()).is_err());
    assert_eq!(fs::read(&t.0).unwrap(), buf);
}
