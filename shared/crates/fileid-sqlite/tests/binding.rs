use fileid_sqlite::types::{Null, Value, ValueRef};
use fileid_sqlite::{Connection, Error, ErrorCode, OptionalExtension, params, params_from_iter};
use std::time::{Duration, Instant};

fn mem() -> Connection {
    Connection::open_in_memory().unwrap()
}

fn round_trip<T: fileid_sqlite::ToSql, U: fileid_sqlite::types::FromSql>(c: &Connection, v: T) -> U {
    c.query_row("SELECT ?1", [v], |r| r.get(0)).unwrap()
}

#[test]
fn every_parameter_type_round_trips() {
    let c = mem();
    assert_eq!(round_trip::<_, i64>(&c, i64::MIN), i64::MIN);
    assert_eq!(round_trip::<_, i64>(&c, i64::MAX), i64::MAX);
    assert_eq!(round_trip::<_, u64>(&c, i64::MAX as u64), i64::MAX as u64);
    assert_eq!(round_trip::<_, i32>(&c, -7i32), -7);
    assert_eq!(round_trip::<_, u32>(&c, u32::MAX), u32::MAX);
    assert_eq!(round_trip::<_, usize>(&c, 42usize), 42);
    assert!(round_trip::<_, bool>(&c, true));
    assert_eq!(round_trip::<_, f64>(&c, -0.1f64), -0.1);
    assert_eq!(round_trip::<_, f32>(&c, 1.5f32), 1.5);
    assert_eq!(round_trip::<_, String>(&c, "héllo \u{1F600}"), "héllo \u{1F600}");
    assert_eq!(round_trip::<_, String>(&c, "a\0b"), "a\0b");
    assert_eq!(round_trip::<_, String>(&c, ""), "");
    assert_eq!(round_trip::<_, Vec<u8>>(&c, vec![0u8, 255, 0]), vec![0, 255, 0]);
    assert_eq!(round_trip::<_, Vec<u8>>(&c, Vec::<u8>::new()), Vec::<u8>::new());
    assert_eq!(round_trip::<_, [u8; 4]>(&c, [1u8, 2, 3, 4]), [1, 2, 3, 4]);
    assert_eq!(round_trip::<_, Option<i64>>(&c, None::<i64>), None);
    assert_eq!(round_trip::<_, Option<String>>(&c, Some("x")), Some("x".to_owned()));
    assert_eq!(round_trip::<_, Value>(&c, Null), Value::Null);
    assert_eq!(round_trip::<_, Value>(&c, Value::Real(2.5)), Value::Real(2.5));

    let big_text = "z".repeat(16 << 20);
    assert_eq!(round_trip::<_, String>(&c, big_text.as_str()).len(), 16 << 20);
    let big_blob = vec![7u8; 16 << 20];
    assert_eq!(round_trip::<_, Vec<u8>>(&c, big_blob.as_slice()), big_blob);
}

#[test]
fn out_of_range_values_fail_like_rusqlite() {
    let c = mem();
    let too_big = c
        .query_row("SELECT ?1", [u64::MAX], |r| r.get::<_, i64>(0))
        .unwrap_err();
    assert!(matches!(too_big, Error::ToSqlConversionFailure(_)), "{too_big:?}");
    let narrow = c.query_row("SELECT 300", [], |r| r.get::<_, u8>(0)).unwrap_err();
    assert_eq!(narrow, Error::IntegralValueOutOfRange(0, 300));
    let negative = c.query_row("SELECT -1", [], |r| r.get::<_, u64>(0)).unwrap_err();
    assert_eq!(negative, Error::IntegralValueOutOfRange(0, -1));
    let wrong = c
        .query_row("SELECT 'x' AS name", [], |r| r.get::<_, i64>("NAME"))
        .unwrap_err();
    assert_eq!(wrong.to_string(), "Invalid column type Text at index: 0, name: name");
    let blob_size = c
        .query_row("SELECT x'0102'", [], |r| r.get::<_, [u8; 4]>(0))
        .unwrap_err();
    assert_eq!(
        blob_size.to_string(),
        "Conversion error from type Blob at index: 0, Cannot read 4 byte value out of 2 byte blob"
    );
    let bad_utf8 = c
        .query_row("SELECT CAST(x'ff' AS TEXT)", [], |r| r.get::<_, String>(0))
        .unwrap_err();
    assert!(matches!(bad_utf8, Error::Utf8Error(0, _)), "{bad_utf8:?}");
    let get_ref = c
        .query_row("SELECT CAST(x'ff' AS TEXT)", [], |r| Ok(r.get_ref(0)?.data_type()))
        .unwrap();
    assert_eq!(get_ref, fileid_sqlite::types::Type::Text);
}

#[test]
fn parameter_forms_bind_in_order() {
    let c = mem();
    c.execute_batch("CREATE TABLE p(a, b, c)").unwrap();
    c.execute("INSERT INTO p VALUES (?1, ?2, ?3)", params![1, "two", 3.0])
        .unwrap();
    c.execute("INSERT INTO p VALUES (?, ?, ?)", (4, "five", Some(6)))
        .unwrap();
    c.execute(
        "INSERT INTO p VALUES (:a, :b, :c)",
        fileid_sqlite::named_params! {":a": 7, ":b": "eight", ":c": Null},
    )
    .unwrap();
    c.execute("INSERT INTO p VALUES (?, ?, ?)", params_from_iter([10, 11, 12]))
        .unwrap();
    let rows: Vec<(i64, String)> = c
        .prepare("SELECT a, CAST(b AS TEXT) FROM p ORDER BY a")
        .unwrap()
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    assert_eq!(
        rows,
        [
            (1, "two".into()),
            (4, "five".into()),
            (7, "eight".into()),
            (10, "11".into())
        ]
    );
    assert_eq!(
        c.execute("INSERT INTO p VALUES (?, ?, ?)", [1, 2]).unwrap_err(),
        Error::InvalidParameterCount(2, 3)
    );
    assert_eq!(
        c.execute("INSERT INTO p VALUES (?, ?, ?)", (1, 2)).unwrap_err(),
        Error::InvalidParameterCount(2, 3)
    );
    assert_eq!(
        c.execute("INSERT INTO p VALUES (?, ?, ?)", params_from_iter([1, 2, 3, 4]))
            .unwrap_err(),
        Error::InvalidParameterCount(4, 3)
    );
}

#[test]
fn query_row_leaves_the_reused_statement_reset() {
    let c = mem();
    c.execute_batch("CREATE TABLE t(a); INSERT INTO t VALUES (1), (2)")
        .unwrap();
    let first: i64 = c.query_row("SELECT a FROM t ORDER BY a", [], |r| r.get(0)).unwrap();
    assert_eq!(first, 1);
    // A statement still positioned on a row would hold the table open and make DROP fail with "table is locked".
    c.execute_batch("DROP TABLE t").unwrap();
    let missing = c
        .query_row("SELECT a FROM t ORDER BY a", [], |r| r.get::<_, i64>(0))
        .unwrap_err();
    assert_eq!(
        missing,
        c.prepare("SELECT a FROM t ORDER BY a").map(|_| ()).unwrap_err()
    );
    assert_eq!(missing.to_string(), "no such table: t");
    assert!(
        c.query_row("SELECT 1 WHERE 0", [], |r| r.get::<_, i64>(0))
            .optional()
            .unwrap()
            .is_none()
    );
}

#[test]
fn reused_statements_follow_schema_changes() {
    let c = mem();
    c.execute_batch("CREATE TABLE t(a)").unwrap();
    c.execute("INSERT INTO t VALUES (?1)", [1]).unwrap();
    let cols = |c: &Connection| {
        c.query_row("SELECT * FROM t", [], |r| Ok(r.as_ref().column_count()))
            .unwrap()
    };
    assert_eq!(cols(&c), 1);
    c.execute_batch("ALTER TABLE t ADD COLUMN b DEFAULT 9").unwrap();
    assert_eq!(cols(&c), 2);
    c.execute_batch("DROP TABLE t; CREATE TABLE t(x, y, z)").unwrap();
    let err = c.execute("INSERT INTO t VALUES (?1)", [1]).unwrap_err();
    assert_eq!(err, c.prepare("INSERT INTO t VALUES (?1)").map(|_| ()).unwrap_err());
    assert_eq!(err.to_string(), "table t has 3 columns but 1 values were supplied");
    c.execute_batch("DROP TABLE t; CREATE TABLE t(a)").unwrap();
    assert_eq!(c.execute("INSERT INTO t VALUES (?1)", [2]).unwrap(), 1);
    assert_eq!(cols(&c), 1);
}

#[test]
fn transactions_commit_and_roll_back() {
    let mut c = mem();
    c.execute_batch("CREATE TABLE t(a UNIQUE)").unwrap();
    let count = |c: &Connection| {
        c.query_row("SELECT count(*) FROM t", [], |r| r.get::<_, i64>(0))
            .unwrap()
    };

    let tx = c.transaction().unwrap();
    tx.execute("INSERT INTO t VALUES (1)", []).unwrap();
    tx.commit().unwrap();
    assert_eq!(count(&c), 1);

    {
        let tx = c.transaction().unwrap();
        tx.execute("INSERT INTO t VALUES (2)", []).unwrap();
        let dup = tx.execute("INSERT INTO t VALUES (1)", []).unwrap_err();
        assert_eq!(dup.sqlite_error_code(), Some(ErrorCode::ConstraintViolation));
    }
    assert_eq!(count(&c), 1);
    assert!(c.is_autocommit());

    {
        let mut tx = c.transaction().unwrap();
        tx.execute("INSERT INTO t VALUES (3)", []).unwrap();
        {
            let mut sp = tx.savepoint().unwrap();
            sp.execute("INSERT INTO t VALUES (4)", []).unwrap();
            {
                let inner = sp.savepoint().unwrap();
                inner.execute("INSERT INTO t VALUES (5)", []).unwrap();
            }
            sp.commit().unwrap();
        }
        {
            let sp = tx.savepoint().unwrap();
            sp.execute("INSERT INTO t VALUES (6)", []).unwrap();
        }
        tx.commit().unwrap();
    }
    let kept: Vec<i64> = c
        .prepare("SELECT a FROM t ORDER BY a")
        .unwrap()
        .query_map([], |r| r.get(0))
        .unwrap()
        .map(Result::unwrap)
        .collect();
    assert_eq!(kept, [1, 3, 4]);

    let tx = c.unchecked_transaction().unwrap();
    let nested = tx.unchecked_transaction().unwrap_err();
    assert_eq!(nested.to_string(), "cannot start a transaction within a transaction");
    tx.rollback().unwrap();
    assert!(c.is_autocommit());

    let tx = c.transaction().unwrap();
    tx.execute_batch("ROLLBACK").unwrap();
    tx.finish().unwrap();
    let commit_without = c.transaction().unwrap();
    commit_without.execute_batch("COMMIT").unwrap();
    assert_eq!(
        commit_without.commit().unwrap_err().to_string(),
        "cannot commit - no transaction is active"
    );
}

#[test]
fn interrupt_stops_a_running_query_from_another_thread() {
    let c = mem();
    let handle = c.get_interrupt_handle();
    let started = Instant::now();
    let interrupter = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(100));
        handle.interrupt();
    });
    let err = c
        .query_row(
            "WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n) SELECT count(*) FROM n",
            [],
            |r| r.get::<_, i64>(0),
        )
        .unwrap_err();
    interrupter.join().unwrap();
    assert_eq!(err.sqlite_error_code(), Some(ErrorCode::OperationInterrupted));
    assert_eq!(err.to_string(), "interrupted");
    assert!(started.elapsed() < Duration::from_secs(30));
    assert_eq!(c.query_row("SELECT 1", [], |r| r.get::<_, i64>(0)).unwrap(), 1);
}

#[test]
fn connection_moves_between_threads() {
    let c = mem();
    c.execute_batch("CREATE TABLE t(a); INSERT INTO t VALUES (5)").unwrap();
    let c = std::thread::spawn(move || {
        assert_eq!(c.query_row("SELECT a FROM t", [], |r| r.get::<_, i64>(0)).unwrap(), 5);
        c
    })
    .join()
    .unwrap();
    assert_eq!(c.query_row("SELECT a FROM t", [], |r| r.get::<_, i64>(0)).unwrap(), 5);
}

#[test]
fn rows_and_value_refs() {
    let c = mem();
    let mut stmt = c.prepare("SELECT 1, 2.5, 'x', x'00', NULL").unwrap();
    let mut rows = stmt.query([]).unwrap();
    let row = rows.next().unwrap().unwrap();
    assert_eq!(row.get_ref(0).unwrap(), ValueRef::Integer(1));
    assert_eq!(row.get_ref(1).unwrap(), ValueRef::Real(2.5));
    assert_eq!(row.get_ref(2).unwrap(), ValueRef::Text(b"x"));
    assert_eq!(row.get_ref(3).unwrap(), ValueRef::Blob(&[0]));
    assert_eq!(row.get_ref(4).unwrap(), ValueRef::Null);
    assert_eq!(row.get_ref(5).unwrap_err(), Error::InvalidColumnIndex(5));
    assert!(rows.next().unwrap().is_none());
    assert!(rows.next().unwrap().is_none());
}

#[test]
fn runtime_errors_from_reused_statements_match_fresh_ones() {
    let c = mem();
    c.execute_batch("CREATE TABLE t(a)").unwrap();
    let sql = "INSERT INTO t VALUES (abs(?1))";
    assert_eq!(c.execute(sql, [5]).unwrap(), 1);
    for _ in 0..2 {
        let err = c.execute(sql, [i64::MIN]).unwrap_err();
        assert_eq!(err.to_string(), "integer overflow");
        assert_eq!(err.sqlite_error_code(), Some(ErrorCode::Unknown));
    }
    assert_eq!(c.execute(sql, [6]).unwrap(), 1);
    let rows: i64 = c.query_row("SELECT count(*) FROM t", [], |r| r.get(0)).unwrap();
    assert_eq!(rows, 2);
    let q = "SELECT abs(?1)";
    assert_eq!(c.query_row(q, [-3], |r| r.get::<_, i64>(0)).unwrap(), 3);
    assert_eq!(
        c.query_row(q, [i64::MIN], |r| r.get::<_, i64>(0))
            .unwrap_err()
            .to_string(),
        "integer overflow"
    );
    assert_eq!(c.query_row(q, [-4], |r| r.get::<_, i64>(0)).unwrap(), 4);
}
