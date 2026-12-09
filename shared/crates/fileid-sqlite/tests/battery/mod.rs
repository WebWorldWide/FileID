// Differential battery: the same source compiles against rusqlite 0.43 (shared/bench/sqlite-old `old_sqlite_parity`, which
// recorded tests/golden/rusqlite-0.43.0.txt) and against fileid-sqlite (tests/parity.rs). Every observable result,
// value and error (Display, Debug, source) is written as one line, so the two outputs must match byte for byte.
// Borrowed arrays and vecs are deliberate: they exercise the parameter forms call sites use.
#![allow(
    clippy::approx_constant,
    clippy::too_many_lines,
    clippy::unreadable_literal,
    clippy::needless_borrows_for_generic_args,
    clippy::useless_vec
)]

use super::sql::types::{Null, Type, Value, ValueRef};
use super::sql::{self, Connection, OpenFlags, OptionalExtension, ToSql, params, params_from_iter};
use std::fmt::{Debug, Write as _};
use std::path::Path;
use std::time::Duration;

struct Out {
    buf: String,
    dir: String,
}

impl Out {
    fn put(&mut self, name: &str, text: &str) {
        let text = text.replace(&self.dir, "<dir>");
        writeln!(self.buf, "{name}: {text}").unwrap();
    }

    fn val(&mut self, name: &str, value: impl Debug) {
        self.put(name, &format!("{value:?}"));
    }

    fn err(&mut self, name: &str, e: &sql::Error) {
        let source = std::error::Error::source(e).map(ToString::to_string);
        self.put(name, &format!("Err display={e} | debug={e:?} | source={source:?}"));
    }

    fn res<T: Debug>(&mut self, name: &str, r: sql::Result<T>) {
        match r {
            Ok(v) => self.put(name, &format!("Ok({v:?})")),
            Err(e) => self.err(name, &e),
        }
    }
}

fn one<T: sql::types::FromSql>(c: &Connection, q: &str) -> sql::Result<T> {
    c.query_row(q, [], |r| r.get(0))
}

pub fn run(dir: &Path) -> String {
    let dir = &std::fs::canonicalize(dir).expect("battery dir exists");
    let mut o = Out {
        buf: String::new(),
        dir: dir.display().to_string(),
    };
    build(&mut o);
    pragmas(&mut o, dir);
    binding(&mut o);
    reading(&mut o);
    statements(&mut o);
    constraints(&mut o);
    transactions(&mut o);
    caches(&mut o);
    files(&mut o, dir);
    busy(&mut o, dir);
    misc(&mut o);
    interrupt(&mut o);
    o.buf
}

fn build(o: &mut Out) {
    let c = Connection::open_in_memory().unwrap();
    o.res("sqlite_version", one::<String>(&c, "SELECT sqlite_version()"));
    o.res("source_id", one::<String>(&c, "SELECT sqlite_source_id()"));
    let mut s = c.prepare("PRAGMA compile_options").unwrap();
    let opts: Vec<String> = s.query_map([], |r| r.get(0)).unwrap().map(Result::unwrap).collect();
    o.val("compile_options", opts);
}

fn pragmas(o: &mut Out, dir: &Path) {
    let names = [
        "journal_mode",
        "synchronous",
        "foreign_keys",
        "page_size",
        "busy_timeout",
        "cache_size",
        "temp_store",
        "mmap_size",
        "recursive_triggers",
        "automatic_index",
        "cell_size_check",
        "secure_delete",
        "auto_vacuum",
        "encoding",
        "locking_mode",
        "query_only",
        "trusted_schema",
        "defer_foreign_keys",
        "legacy_alter_table",
        "reverse_unordered_selects",
        "wal_autocheckpoint",
        "journal_size_limit",
        "max_page_count",
        "threads",
        "soft_heap_limit",
        "hard_heap_limit",
        "analysis_limit",
        "user_version",
        "application_id",
        "fullfsync",
        "checkpoint_fullfsync",
        "ignore_check_constraints",
        "count_changes",
        "short_column_names",
        "full_column_names",
        "empty_result_callbacks",
        "cache_spill",
    ];
    let file = dir.join("pragmas.sqlite");
    for (label, c) in [
        ("mem", Connection::open_in_memory().unwrap()),
        ("file", Connection::open(&file).unwrap()),
    ] {
        for name in names {
            let r = c
                .query_row(&format!("PRAGMA {name}"), [], |r| r.get::<_, Value>(0))
                .optional();
            o.res(&format!("pragma.{label}.{name}"), r);
        }
        o.res(&format!("autocommit.{label}"), Ok::<_, sql::Error>(c.is_autocommit()));
        o.res(&format!("readonly.{label}"), c.is_readonly(sql::MAIN_DB));
        o.val(&format!("path.{label}"), c.path());
    }
}

fn roundtrip(o: &mut Out, c: &Connection, name: &str, value: &dyn ToSql) {
    c.execute("DELETE FROM t", []).unwrap();
    let r = c.execute("INSERT INTO t(v) VALUES (?1)", params![value]);
    match r {
        Err(e) => o.err(&format!("bind.{name}"), &e),
        Ok(n) => {
            let row = c.query_row("SELECT typeof(v), quote(v), length(v), v FROM t", [], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, Option<i64>>(2)?,
                    r.get::<_, Value>(3)?,
                ))
            });
            match row {
                Ok((ty, quoted, len, v)) => {
                    let quoted: String = quoted.chars().take(80).collect();
                    let shown = match v {
                        Value::Text(ref s) if s.len() > 80 => format!("Text(len {})", s.len()),
                        Value::Blob(ref b) if b.len() > 80 => format!("Blob(len {})", b.len()),
                        ref other => format!("{other:?}"),
                    };
                    o.put(
                        &format!("bind.{name}"),
                        &format!("n={n} type={ty} quote={quoted} len={len:?} value={shown}"),
                    );
                }
                Err(e) => o.err(&format!("bind.{name}.read"), &e),
            }
        }
    }
}

fn binding(o: &mut Out) {
    let c = Connection::open_in_memory().unwrap();
    c.execute_batch("CREATE TABLE t(v)").unwrap();
    let big_text: String = "é0123456789".repeat(100_000);
    let big_blob: Vec<u8> = (0..4_000_000u32)
        .map(|i| (i.wrapping_mul(2654435761) >> 24) as u8)
        .collect();
    let none: Option<i64> = None;
    let cases: Vec<(&str, Box<dyn ToSql>)> = vec![
        ("i8min", Box::new(i8::MIN)),
        ("i16max", Box::new(i16::MAX)),
        ("i32min", Box::new(i32::MIN)),
        ("i32max", Box::new(i32::MAX)),
        ("i64min", Box::new(i64::MIN)),
        ("i64max", Box::new(i64::MAX)),
        ("zero", Box::new(0i64)),
        ("u8max", Box::new(u8::MAX)),
        ("u16max", Box::new(u16::MAX)),
        ("u32max", Box::new(u32::MAX)),
        ("u64ok", Box::new(i64::MAX as u64)),
        ("u64max", Box::new(u64::MAX)),
        ("u64over", Box::new(i64::MAX as u64 + 1)),
        ("usize", Box::new(42usize)),
        ("usizemax", Box::new(usize::MAX)),
        ("isize", Box::new(-42isize)),
        ("f32", Box::new(1.1f32)),
        ("f32max", Box::new(f32::MAX)),
        ("f64", Box::new(3.141592653589793f64)),
        ("f64min", Box::new(f64::MIN_POSITIVE)),
        ("f64sub", Box::new(5e-324f64)),
        ("f64negzero", Box::new(-0.0f64)),
        ("f64inf", Box::new(f64::INFINITY)),
        ("f64neginf", Box::new(f64::NEG_INFINITY)),
        ("f64nan", Box::new(f64::NAN)),
        ("bool_true", Box::new(true)),
        ("bool_false", Box::new(false)),
        ("str_empty", Box::new("")),
        ("str", Box::new("héllo ☃ 𝄞")),
        ("str_nul", Box::new("a\0b")),
        ("string", Box::new(String::from("owned"))),
        ("string_empty", Box::new(String::new())),
        ("blob_empty", Box::new(Vec::<u8>::new())),
        ("blob", Box::new(vec![0u8, 1, 2, 255])),
        ("array4", Box::new([9u8, 8, 7, 6])),
        ("none", Box::new(none)),
        ("some", Box::new(Some(5i64))),
        ("some_str", Box::new(Some("x"))),
        ("null", Box::new(Null)),
        ("value_null", Box::new(Value::Null)),
        ("value_int", Box::new(Value::Integer(-7))),
        ("value_real", Box::new(Value::Real(2.5))),
        ("value_text", Box::new(Value::Text("vt".into()))),
        ("value_blob", Box::new(Value::Blob(vec![1, 2]))),
        ("value_blob_empty", Box::new(Value::Blob(vec![]))),
        ("big_text", Box::new(big_text.clone())),
        ("big_blob", Box::new(big_blob.clone())),
        ("box_str", Box::new(Box::<str>::from("boxed"))),
        ("cow", Box::new(std::borrow::Cow::Borrowed("cow"))),
        ("nonzero", Box::new(std::num::NonZeroI64::new(3).unwrap())),
    ];
    for (name, value) in &cases {
        roundtrip(o, &c, name, value.as_ref());
    }
    roundtrip(o, &c, "big_text2", &big_text);
    o.res(
        "big_text.ok",
        one::<String>(&c, "SELECT v FROM t").map(|back| back == big_text),
    );
    roundtrip(o, &c, "big_blob2", &big_blob);
    o.res(
        "big_blob.ok",
        one::<Vec<u8>>(&c, "SELECT v FROM t").map(|back| back == big_blob),
    );

    c.execute_batch("CREATE TABLE m(a, b, c, d)").unwrap();
    o.res(
        "tuple",
        c.execute("INSERT INTO m VALUES (?1, ?2, ?3, ?4)", (1, "two", 3.0, None::<i64>)),
    );
    o.res(
        "array",
        c.execute("INSERT INTO m VALUES (?1, ?2, ?3, ?4)", [1, 2, 3, 4]),
    );
    o.res(
        "array_ref",
        c.execute("INSERT INTO m VALUES (?, ?, ?, ?)", &["a", "b", "c", "d"]),
    );
    let values = vec![
        Value::Integer(1),
        Value::Text("t".into()),
        Value::Real(0.5),
        Value::Null,
    ];
    o.res(
        "from_iter",
        c.execute("INSERT INTO m VALUES (?, ?, ?, ?)", params_from_iter(values.iter())),
    );
    let boxed: Vec<Box<dyn ToSql>> = vec![
        Box::new(1),
        Box::new("s".to_owned()),
        Box::new(None::<f64>),
        Box::new(4u32),
    ];
    o.res(
        "boxed_iter",
        c.execute("INSERT INTO m VALUES (?, ?, ?, ?)", params_from_iter(boxed.iter())),
    );
    o.res(
        "named",
        c.execute(
            "INSERT INTO m VALUES (:a, :b, :c, :d)",
            &[(":a", &1 as &dyn ToSql), (":b", &2), (":c", &3), (":d", &4)],
        ),
    );
    o.res(
        "named_macro",
        c.execute(
            "INSERT INTO m VALUES (:a, :b, :c, :d)",
            sql::named_params! {":a": 5, ":b": "x", ":c": 1.5, ":d": Null},
        ),
    );
    o.res(
        "named_missing",
        c.execute("INSERT INTO m VALUES (:a, :b, :c, :d)", &[(":zz", &1 as &dyn ToSql)]),
    );
    o.res(
        "numbered",
        c.execute("INSERT INTO m VALUES (?4, ?3, ?2, ?1)", params![1, 2, 3, 4]),
    );
    o.res(
        "count.too_few",
        c.execute("INSERT INTO m VALUES (?, ?, ?, ?)", params![1, 2]),
    );
    o.res(
        "count.too_many",
        c.execute("INSERT INTO m VALUES (?, ?, ?, ?)", params![1, 2, 3, 4, 5]),
    );
    o.res("count.empty", c.execute("INSERT INTO m VALUES (?, ?, ?, ?)", []));
    o.res(
        "count.iter_short",
        c.execute("INSERT INTO m VALUES (?, ?, ?, ?)", params_from_iter([1, 2, 3])),
    );
    o.res(
        "count.iter_long",
        c.execute(
            "INSERT INTO m VALUES (?, ?, ?, ?)",
            params_from_iter([1, 2, 3, 4, 5, 6]),
        ),
    );
    o.res("count.tuple", c.execute("INSERT INTO m VALUES (?, ?, ?, ?)", (1, 2)));
    o.res("count.unit", c.execute("SELECT 1 WHERE 0", ()));
    o.res("count.none_needed", c.execute("DELETE FROM m WHERE 0", params![1]));
    o.res(
        "gap",
        c.execute("INSERT INTO m VALUES (?1, ?3, NULL, NULL)", params![1, 2, 3]),
    );
    o.res(
        "gap2",
        c.execute("INSERT INTO m VALUES (?1, ?3, NULL, NULL)", params![1, 2]),
    );
    let rows: sql::Result<Vec<(Value, Value, Value, Value)>> = c
        .prepare("SELECT a, b, c, d FROM m ORDER BY rowid")
        .unwrap()
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))
        .unwrap()
        .collect();
    o.res("m.rows", rows);
}

fn reading(o: &mut Out) {
    let c = Connection::open_in_memory().unwrap();
    c.execute_batch(
        "CREATE TABLE r(i INTEGER, big INTEGER, neg INTEGER, f REAL, t TEXT, b BLOB, n, bad, b3 BLOB, two INTEGER);
         INSERT INTO r VALUES (300, 9223372036854775807, -1, 2.5, 'text', x'0102', NULL, CAST(x'ff41' AS TEXT), x'010203', 2);",
    )
    .unwrap();
    macro_rules! get {
        ($name:literal, $ty:ty, $col:expr) => {
            let r = c.query_row("SELECT * FROM r", [], |r| r.get::<_, $ty>($col));
            o.res(concat!("get.", $name), r);
        };
    }
    get!("i.i64", i64, 0);
    get!("i.i32", i32, 0);
    get!("i.u8", u8, 0);
    get!("i.i8", i8, 0);
    get!("i.u16", u16, 0);
    get!("i.f64", f64, 0);
    get!("i.f32", f32, 0);
    get!("i.bool", bool, 0);
    get!("i.string", String, 0);
    get!("i.blob", Vec<u8>, 0);
    get!("i.value", Value, 0);
    get!("big.i32", i32, 1);
    get!("big.u32", u32, 1);
    get!("big.u64", u64, 1);
    get!("big.usize", usize, 1);
    get!("big.isize", isize, 1);
    get!("big.f64", f64, 1);
    get!("neg.u64", u64, 2);
    get!("neg.u32", u32, 2);
    get!("neg.usize", usize, 2);
    get!("neg.nonzero", std::num::NonZeroU32, 2);
    get!("f.f64", f64, 3);
    get!("f.f32", f32, 3);
    get!("f.i64", i64, 3);
    get!("f.string", String, 3);
    get!("f.bool", bool, 3);
    get!("t.string", String, 4);
    get!("t.box", Box<str>, 4);
    get!("t.i64", i64, 4);
    get!("t.blob", Vec<u8>, 4);
    get!("t.f64", f64, 4);
    get!("t.value", Value, 4);
    get!("b.blob", Vec<u8>, 5);
    get!("b.string", String, 5);
    get!("b.array2", [u8; 2], 5);
    get!("b.array4", [u8; 4], 5);
    get!("b.boxed", Box<[u8]>, 5);
    get!("n.i64", i64, 6);
    get!("n.opt_i64", Option<i64>, 6);
    get!("n.opt_string", Option<String>, 6);
    get!("n.string", String, 6);
    get!("n.value", Value, 6);
    get!("n.f64", f64, 6);
    get!("n.bool", bool, 6);
    get!("n.blob", Vec<u8>, 6);
    get!("bad.string", String, 7);
    get!("bad.opt_string", Option<String>, 7);
    get!("bad.value", Value, 7);
    get!("bad.blob", Vec<u8>, 7);
    get!("b3.array4", [u8; 4], 8);
    get!("two.bool", bool, 9);
    get!("two.opt_bool", Option<bool>, 9);
    get!("oob", i64, 99);
    get!("byname", i64, "I");
    get!("byname_missing", i64, "nope");
    get!("byname_text", String, "t");
    let refs = c.query_row("SELECT * FROM r", [], |r| {
        let mut out = Vec::new();
        for i in 0..10 {
            let v = r.get_ref(i)?;
            out.push(format!("{:?}/{}", v, v.data_type()));
        }
        Ok(out)
    });
    o.res("get_ref", refs);
    o.res(
        "get_ref.oob",
        c.query_row("SELECT 1", [], |r| r.get_ref(5).map(|v| format!("{v:?}"))),
    );
    let blob = c.query_row("SELECT b FROM r", [], |r| {
        Ok(r.get_ref(0)?.as_blob().map(<[u8]>::to_vec))
    });
    o.res("as_blob", blob.map(|b| b.map_err(|e| e.to_string())));
    let not_blob = c.query_row("SELECT t FROM r", [], |r| {
        Ok(r.get_ref(0)?.as_blob().map(<[u8]>::to_vec))
    });
    o.res("as_blob.text", not_blob.map(|b| b.map_err(|e| format!("{e} / {e:?}"))));
    let as_str = c.query_row("SELECT t, i FROM r", [], |r| {
        Ok((r.get_ref(0)?.as_str().map(str::to_owned), r.get_ref(1)?.as_i64()))
    });
    o.res(
        "as_str",
        as_str.map(|(a, b)| (a.map_err(|e| e.to_string()), b.map_err(|e| e.to_string()))),
    );
    o.val(
        "type.display",
        [Type::Null, Type::Integer, Type::Real, Type::Text, Type::Blob].map(|t| format!("[{t:>8}]")),
    );
    let vr: ValueRef<'_> = ValueRef::Text(b"x");
    o.val("valueref.debug", vr);
    o.val(
        "value.data_type",
        (Value::Real(1.0).data_type(), Value::Null.data_type()),
    );
}

fn statements(o: &mut Out) {
    let c = Connection::open_in_memory().unwrap();
    c.execute_batch("CREATE TABLE s(id INTEGER PRIMARY KEY, x TEXT); INSERT INTO s(x) VALUES ('a'), ('b');")
        .unwrap();
    o.res(
        "no_rows",
        c.query_row("SELECT x FROM s WHERE id = 99", [], |r| r.get::<_, String>(0)),
    );
    o.res(
        "no_rows.optional",
        c.query_row("SELECT x FROM s WHERE id = 99", [], |r| r.get::<_, String>(0))
            .optional(),
    );
    o.res(
        "first_of_many",
        c.query_row("SELECT x FROM s ORDER BY id", [], |r| r.get::<_, String>(0)),
    );
    o.res("execute_select", c.execute("SELECT 1", []));
    o.res("execute_select_empty", c.execute("SELECT 1 WHERE 0", []));
    o.res("execute_pragma_get", c.execute("PRAGMA journal_mode", []));
    o.res("execute_pragma_set", c.execute("PRAGMA cache_size = 123", []));
    o.res(
        "execute_returning",
        c.execute("INSERT INTO s(x) VALUES ('r') RETURNING id", []),
    );
    o.res("multiple", c.execute("SELECT 1; SELECT 2", []));
    o.res("multiple_bad_tail", c.execute("SELECT 1; SELEC 2", []));
    o.res("multiple.prepare", c.prepare("SELECT 1; SELECT 2").map(|_| ()));
    o.res(
        "multiple.query_row",
        c.query_row("SELECT 1; SELECT 2", [], |r| r.get::<_, i64>(0)),
    );
    o.res("empty", c.execute("", []));
    o.res("empty_ws", c.execute("   \n\t ", []));
    o.res("empty_comment", c.execute("-- only a comment", []));
    o.res("empty.prepare", c.prepare("/* c */").map(|_| ()));
    o.res("empty.query_row", c.query_row("", [], |r| r.get::<_, i64>(0)));
    o.res("trailing_semicolon", c.execute("UPDATE s SET x = x;  ", []));
    o.res("trailing_comment", c.execute("UPDATE s SET x = x -- done", []));
    o.res(
        "trailing_semicolon_comment",
        c.execute("UPDATE s SET x = x; /* done */ ", []),
    );
    o.res("leading_ws_syntax", c.execute("   SELEC 1", []));
    o.res("syntax", c.execute("SELEC 1", []));
    o.res(
        "syntax.query_row",
        c.query_row("SELECT FROM", [], |r| r.get::<_, i64>(0)),
    );
    o.res("syntax.prepare_cached", c.prepare_cached("SELECT (").map(|_| ()));
    o.res("no_table", c.execute("INSERT INTO missing VALUES (1)", []));
    o.res(
        "no_table.query_row",
        c.query_row("SELECT * FROM missing", [], |r| r.get::<_, i64>(0)),
    );
    o.res(
        "no_column",
        c.query_row("SELECT nope FROM s", [], |r| r.get::<_, i64>(0)),
    );
    o.res("no_function", c.query_row("SELECT nofn(1)", [], |r| r.get::<_, i64>(0)));
    o.res(
        "runtime_error",
        c.query_row("SELECT json_extract('{bad', '$.a')", [], |r| r.get::<_, i64>(0)),
    );
    o.res(
        "runtime_error.execute",
        c.execute("UPDATE s SET x = json_extract('{bad', '$.a')", []),
    );
    o.res(
        "overflow",
        c.query_row("SELECT 9223372036854775807 + 1", [], |r| r.get::<_, Value>(0)),
    );
    o.res(
        "abs_overflow",
        c.query_row("SELECT abs(-9223372036854775808)", [], |r| r.get::<_, Value>(0)),
    );
    o.res(
        "too_big_string",
        c.query_row("SELECT zeroblob(2000000000)", [], |r| r.get::<_, Value>(0).map(|_| ())),
    );
    let mut ins = c.prepare("INSERT INTO s(x) VALUES (?1)").unwrap();
    o.res("insert", ins.insert(["c"]));
    o.res("insert.again", ins.insert(["d"]));
    o.val("last_insert_rowid", c.last_insert_rowid());
    let mut upd = c.prepare("UPDATE s SET x = ?1 WHERE id = 999").unwrap();
    o.res("insert.zero_changes", upd.insert(["zz"]));
    let mut upd = c.prepare("UPDATE s SET x = x").unwrap();
    o.res("insert.many_changes", upd.insert([]));
    o.res("execute.changes", c.execute("UPDATE s SET x = upper(x)", []));
    let mut q = c.prepare("SELECT id, x FROM s WHERE id > ?1 ORDER BY id").unwrap();
    o.val("column_count", q.column_count());
    o.val("column_names", q.column_names().collect::<Vec<_>>());
    o.res("exists", q.exists([2]));
    o.res("exists.none", q.exists([100]));
    let mut rows = q.query([1]).unwrap();
    let mut seen = Vec::new();
    while let Some(row) = rows.next().unwrap() {
        seen.push((row.get::<_, i64>(0).unwrap(), row.get::<_, String>("x").unwrap()));
    }
    o.val("rows.next", seen);
    o.res("rows.after_end", rows.next().map(|r| r.is_some()));
    drop(rows);
    let mapped: sql::Result<Vec<String>> = q.query_map([0], |r| r.get(1)).unwrap().collect();
    o.res("query_map", mapped);
    let partial: Vec<sql::Result<i64>> = q.query_map([0], |r| r.get(0)).unwrap().take(2).collect();
    o.val("query_map.partial", partial);
    let mixed: Vec<sql::Result<i64>> = q.query_map([0], |r| r.get(1)).unwrap().collect();
    o.val(
        "query_map.err_each_row",
        mixed
            .iter()
            .map(|r| r.as_ref().map_err(ToString::to_string))
            .collect::<Vec<_>>(),
    );
    o.res("stmt.query_row", q.query_row([1], |r| r.get::<_, String>(1)));
    o.res("stmt.query_row.none", q.query_row([100], |r| r.get::<_, String>(1)));
    o.res("stmt.count_err", q.query_row([1, 2], |r| r.get::<_, String>(1)));
    let mut del = c.prepare("DELETE FROM s WHERE id = ?1").unwrap();
    o.res("stmt.execute", del.execute([1]));
    o.res("stmt.execute.none", del.execute([1]));
    o.res("stmt.execute_select", q.execute([1]));
    o.res(
        "generate_series",
        c.prepare("SELECT value FROM generate_series(1, 5)").map(|_| ()),
    );
    let values: sql::Result<Vec<i64>> = c
        .prepare("WITH RECURSIVE n(v) AS (SELECT 1 UNION ALL SELECT v + 1 FROM n WHERE v < 1000) SELECT v FROM n")
        .unwrap()
        .query_map([], |r| r.get(0))
        .unwrap()
        .collect();
    o.val("cte.sum", values.map(|v| v.iter().sum::<i64>()));
    let e = c.execute("SELEC", []).unwrap_err();
    o.val("error.eq", e == c.execute("SELEC", []).unwrap_err());
}

fn constraints(o: &mut Out) {
    let c = Connection::open_in_memory().unwrap();
    c.execute_batch(
        "CREATE TABLE p(id INTEGER PRIMARY KEY, name TEXT NOT NULL UNIQUE, n INTEGER CHECK (n >= 0));
         CREATE TABLE ch(id INTEGER PRIMARY KEY, p INTEGER NOT NULL REFERENCES p(id));
         CREATE TABLE tr(v);
         CREATE TRIGGER tr_abort BEFORE INSERT ON tr WHEN NEW.v = 'abort' BEGIN SELECT RAISE(ABORT, 'trigger said no'); END;
         CREATE TRIGGER tr_fail BEFORE INSERT ON tr WHEN NEW.v = 'fail' BEGIN SELECT RAISE(FAIL, 'trigger failed'); END;
         CREATE TRIGGER tr_ignore BEFORE INSERT ON tr WHEN NEW.v = 'ignore' BEGIN SELECT RAISE(IGNORE); END;
         INSERT INTO p VALUES (1, 'one', 1);",
    )
    .unwrap();
    o.res("unique", c.execute("INSERT INTO p(name, n) VALUES ('one', 2)", []));
    o.res("pk", c.execute("INSERT INTO p(id, name, n) VALUES (1, 'x', 2)", []));
    o.res("notnull", c.execute("INSERT INTO p(name, n) VALUES (NULL, 2)", []));
    o.res("check", c.execute("INSERT INTO p(name, n) VALUES ('neg', -1)", []));
    o.res("fk", c.execute("INSERT INTO ch(p) VALUES (42)", []));
    o.res(
        "fk.delete_parent",
        c.execute_batch("INSERT INTO ch(p) VALUES (1); DELETE FROM p WHERE id = 1;"),
    );
    o.res("trigger.abort", c.execute("INSERT INTO tr VALUES ('abort')", []));
    o.res("trigger.fail", c.execute("INSERT INTO tr VALUES ('fail')", []));
    o.res("trigger.ignore", c.execute("INSERT INTO tr VALUES ('ignore')", []));
    o.res(
        "conflict.ignore",
        c.execute("INSERT OR IGNORE INTO p(id, name, n) VALUES (1, 'x', 2)", []),
    );
    o.res(
        "conflict.replace",
        c.execute("INSERT OR REPLACE INTO p(id, name, n) VALUES (5, 'five', 5)", []),
    );
    o.res(
        "upsert",
        c.execute(
            "INSERT INTO p(id, name, n) VALUES (5, 'five', 6) ON CONFLICT(id) DO UPDATE SET n = excluded.n",
            [],
        ),
    );
    let mut st = c.prepare("INSERT INTO p(name, n) VALUES (?1, ?2)").unwrap();
    o.res("stmt.unique", st.execute(params!["one", 1]));
    o.res("stmt.ok_after_error", st.execute(params!["two", 2]));
    let mut cached = c.prepare_cached("INSERT INTO p(name, n) VALUES (?1, ?2)").unwrap();
    o.res("cached.unique", cached.execute(params!["two", 1]));
    drop(cached);
    o.res(
        "cached.again",
        c.prepare_cached("INSERT INTO p(name, n) VALUES (?1, ?2)")
            .unwrap()
            .execute(params!["three", 3]),
    );
    c.execute_batch("BEGIN").unwrap();
    o.res("tx.unique", c.execute("INSERT INTO p(name, n) VALUES ('one', 2)", []));
    o.val("tx.still_open", !c.is_autocommit());
    o.res(
        "tx.insert_after",
        c.execute("INSERT INTO p(name, n) VALUES ('four', 4)", []),
    );
    c.execute_batch("COMMIT").unwrap();
    o.res("count", one::<i64>(&c, "SELECT count(*) FROM p"));
    let q = c.query_row("SELECT count(*) FROM p WHERE name = ?1", ["four"], |r| {
        r.get::<_, i64>(0)
    });
    o.res("tx.committed", q);
    o.res(
        "batch.partial",
        c.execute_batch("INSERT INTO tr VALUES (1); INSERT INTO p(name) VALUES (NULL); INSERT INTO tr VALUES (2);"),
    );
    o.res("batch.partial.count", one::<i64>(&c, "SELECT count(*) FROM tr"));
}

fn transactions(o: &mut Out) {
    let mut c = Connection::open_in_memory().unwrap();
    c.execute_batch("CREATE TABLE x(v INTEGER UNIQUE)").unwrap();
    {
        let tx = c.transaction().unwrap();
        tx.execute("INSERT INTO x VALUES (1)", []).unwrap();
        o.val("tx.autocommit_inside", tx.is_autocommit());
        o.res("tx.commit", tx.commit());
    }
    {
        let tx = c.transaction().unwrap();
        tx.execute("INSERT INTO x VALUES (2)", []).unwrap();
    }
    o.res("tx.drop_rolls_back", one::<i64>(&c, "SELECT count(*) FROM x"));
    {
        let tx = c.transaction().unwrap();
        tx.execute("INSERT INTO x VALUES (3)", []).unwrap();
        o.res("tx.rollback", tx.rollback());
    }
    o.res("tx.after_rollback", one::<i64>(&c, "SELECT count(*) FROM x"));
    {
        let mut tx = c.transaction().unwrap();
        tx.execute("INSERT INTO x VALUES (10)", []).unwrap();
        {
            let sp = tx.savepoint().unwrap();
            sp.execute("INSERT INTO x VALUES (11)", []).unwrap();
            o.res("sp.commit", sp.commit());
        }
        {
            let mut sp = tx.savepoint().unwrap();
            sp.execute("INSERT INTO x VALUES (12)", []).unwrap();
            o.res("sp.rollback", sp.rollback());
            sp.execute("INSERT INTO x VALUES (13)", []).unwrap();
            o.res("sp.commit_after_rollback", sp.commit());
        }
        {
            let mut sp = tx.savepoint().unwrap();
            sp.execute("INSERT INTO x VALUES (14)", []).unwrap();
            {
                let inner = sp.savepoint().unwrap();
                inner.execute("INSERT INTO x VALUES (15)", []).unwrap();
            }
            o.res("sp.nested_unique", sp.execute("INSERT INTO x VALUES (14)", []));
        }
        o.res("tx.commit_nested", tx.commit());
    }
    o.res(
        "sp.values",
        c.prepare("SELECT v FROM x ORDER BY v")
            .unwrap()
            .query_map([], |r| r.get::<_, i64>(0))
            .unwrap()
            .collect::<sql::Result<Vec<_>>>(),
    );
    {
        let tx = c.unchecked_transaction().unwrap();
        o.res("tx.nested_begin", c.unchecked_transaction().map(|_| ()));
        tx.execute("INSERT INTO x VALUES (20)", []).unwrap();
        o.res("tx.unique_in_tx", tx.execute("INSERT INTO x VALUES (20)", []));
        o.res("tx.commit_after_error", tx.commit());
    }
    o.res("tx.value_20", one::<i64>(&c, "SELECT count(*) FROM x WHERE v = 20"));
    {
        let tx = c.unchecked_transaction().unwrap();
        tx.execute_batch("COMMIT").unwrap();
        o.res("tx.commit_when_closed", tx.commit());
    }
    {
        let tx = c.unchecked_transaction().unwrap();
        tx.execute_batch("ROLLBACK").unwrap();
        o.res("tx.rollback_when_closed", tx.rollback());
    }
    {
        let _tx = c.unchecked_transaction().unwrap();
        c.execute_batch("ROLLBACK").unwrap();
    }
    o.val("tx.autocommit_after_drop", c.is_autocommit());
    o.res("commit_without_tx", c.execute_batch("COMMIT"));
    o.res("rollback_without_tx", c.execute_batch("ROLLBACK"));
    o.res("release_unknown", c.execute_batch("RELEASE nope"));
}

fn caches(o: &mut Out) {
    let c = Connection::open_in_memory().unwrap();
    c.execute_batch("CREATE TABLE c(a); INSERT INTO c VALUES (1);").unwrap();
    for sql in ["SELECT * FROM c", "  SELECT * FROM c  ", "SELECT * FROM c;"] {
        let r = c
            .prepare_cached(sql)
            .and_then(|mut s| s.query_row([], |r| r.get::<_, i64>(0)));
        o.res(&format!("cached.{sql:?}"), r);
    }
    let cols = |c: &Connection| c.prepare_cached("SELECT * FROM c").map(|s| s.column_count());
    o.res("cached.cols_before", cols(&c));
    c.execute_batch("ALTER TABLE c ADD COLUMN b DEFAULT 7").unwrap();
    o.res("cached.cols_after_alter", cols(&c));
    o.res(
        "cached.row_after_alter",
        c.prepare_cached("SELECT * FROM c")
            .and_then(|mut s| s.query_row([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?)))),
    );
    o.res(
        "cached.select_b",
        c.prepare_cached("SELECT b FROM c")
            .and_then(|mut s| s.query_row([], |r| r.get::<_, i64>(0))),
    );
    c.execute_batch("ALTER TABLE c DROP COLUMN b").unwrap();
    o.res(
        "cached.select_b_dropped",
        c.prepare_cached("SELECT b FROM c")
            .and_then(|mut s| s.query_row([], |r| r.get::<_, i64>(0))),
    );
    o.res(
        "cached.insert_b_dropped",
        c.prepare_cached("INSERT INTO c(a, b) VALUES (1, 2)")
            .and_then(|mut s| s.execute([])),
    );
    c.set_prepared_statement_cache_capacity(0);
    o.res(
        "cached.cap0",
        c.prepare_cached("SELECT a FROM c")
            .and_then(|mut s| s.query_row([], |r| r.get::<_, i64>(0))),
    );
    c.set_prepared_statement_cache_capacity(2);
    for i in 0..5 {
        let sql = format!("SELECT a + {i} FROM c");
        o.res(
            &format!("cached.cap2.{i}"),
            c.prepare_cached(&sql)
                .and_then(|mut s| s.query_row([], |r| r.get::<_, i64>(0))),
        );
    }
    {
        let mut a = c.prepare_cached("SELECT a FROM c").unwrap();
        let mut b = c.prepare_cached("SELECT a FROM c").unwrap();
        o.res(
            "cached.twice_at_once",
            a.query_row([], |r| r.get::<_, i64>(0))
                .and_then(|x| Ok((x, b.query_row([], |r| r.get::<_, i64>(0))?))),
        );
    }
    {
        let mut active = c.prepare_cached("SELECT a FROM c").unwrap();
        let mut rows = active.query([]).unwrap();
        let _ = rows.next();
        o.res("locked.drop_while_reading", c.execute("DROP TABLE c", []));
    }

    // Connection::execute and Connection::query_row must behave as if every call prepared afresh.
    let d = Connection::open_in_memory().unwrap();
    d.execute_batch("CREATE TABLE d(a, b); INSERT INTO d VALUES (1, 2);")
        .unwrap();
    let q = |d: &Connection| d.query_row("SELECT a FROM d", [], |r| r.get::<_, i64>(0));
    let qb = |d: &Connection| d.query_row("SELECT b FROM d WHERE a = ?1", [1], |r| r.get::<_, i64>(0));
    let ins = |d: &Connection, v: i64| d.execute("INSERT INTO d(a, b) VALUES (?1, ?1)", [v]);
    o.res("implicit.q1", q(&d));
    o.res("implicit.qb1", qb(&d));
    o.res("implicit.ins1", ins(&d, 5));
    d.execute_batch("ALTER TABLE d DROP COLUMN b").unwrap();
    o.res("implicit.q_after_drop_col", q(&d));
    o.res("implicit.qb_after_drop_col", qb(&d));
    o.res("implicit.ins_after_drop_col", ins(&d, 6));
    o.res(
        "implicit.ins_after_drop_col_bad_param",
        d.execute("INSERT INTO d(a, b) VALUES (?1, ?1)", [u64::MAX]),
    );
    d.execute_batch("ALTER TABLE d ADD COLUMN b").unwrap();
    o.res("implicit.qb_after_readd", qb(&d));
    o.res("implicit.ins_after_readd", ins(&d, 7));
    d.execute_batch("DROP TABLE d").unwrap();
    o.res("implicit.q_after_drop_table", q(&d));
    o.res("implicit.ins_after_drop_table", ins(&d, 8));
    o.res(
        "implicit.count_after_drop_table",
        d.execute("INSERT INTO d(a, b) VALUES (?1, ?1)", [1, 2]),
    );
    d.execute_batch("CREATE TABLE d(b, a); INSERT INTO d VALUES (20, 10);")
        .unwrap();
    o.res("implicit.q_recreated", q(&d));
    o.res(
        "implicit.qb_recreated",
        d.query_row("SELECT b FROM d WHERE a = ?1", [10], |r| r.get::<_, i64>(0)),
    );
    d.execute_batch("CREATE TEMP TABLE d(a); INSERT INTO temp.d VALUES (99);")
        .unwrap();
    o.res("implicit.q_temp_shadow", q(&d));
    d.execute_batch("DROP TABLE temp.d").unwrap();
    o.res("implicit.q_unshadowed", q(&d));
    d.execute_batch("ALTER TABLE d RENAME TO d2").unwrap();
    o.res("implicit.q_renamed", q(&d));
    d.execute_batch("CREATE VIEW d AS SELECT a + 1000 AS a FROM d2")
        .unwrap();
    o.res("implicit.q_view", q(&d));
    o.res(
        "implicit.runtime_err_twice.1",
        d.query_row("SELECT json_extract(?1, '$.a')", ["{bad"], |r| r.get::<_, i64>(0)),
    );
    o.res(
        "implicit.runtime_err_twice.2",
        d.query_row("SELECT json_extract(?1, '$.a')", ["{bad"], |r| r.get::<_, i64>(0)),
    );
    o.res(
        "implicit.runtime_ok",
        d.query_row("SELECT json_extract(?1, '$.a')", ["{\"a\":3}"], |r| r.get::<_, i64>(0)),
    );
    for v in [100, 200, 100] {
        o.res(
            &format!("pragma.cache_size.set{v}"),
            d.execute(&format!("PRAGMA cache_size = {v}"), []),
        );
    }
    o.res("pragma.cache_size.read", one::<i64>(&d, "PRAGMA cache_size"));
    for v in ["OFF", "ON", "OFF"] {
        o.res(
            &format!("pragma.fk.{v}"),
            d.execute(&format!("PRAGMA foreign_keys = {v}"), []),
        );
    }
    o.res("pragma.fk.read", one::<i64>(&d, "PRAGMA foreign_keys"));
    d.execute("PRAGMA foreign_keys = ON", []).unwrap();
    for v in [1, 0, 1, 0] {
        d.execute(&format!("PRAGMA query_only = {v}"), []).unwrap();
        o.res(
            &format!("pragma.query_only.{v}"),
            d.execute("INSERT INTO d2 VALUES (1, 1)", []),
        );
    }
    let e = Connection::open_in_memory().unwrap();
    e.execute_batch("CREATE TABLE e(k INTEGER PRIMARY KEY, v)").unwrap();
    for i in 0..3 {
        o.res(
            &format!("implicit.insert_or_fail.{i}"),
            e.execute("INSERT INTO e VALUES (1, ?1)", [i]),
        );
    }
    o.res(
        "implicit.e.rows",
        e.query_row("SELECT count(*), max(v) FROM e", [], |r| {
            Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?))
        }),
    );
}

fn files(o: &mut Out, dir: &Path) {
    let missing_dir = dir.join("missing").join("sub").join("db.sqlite");
    o.res("open.missing_dir", Connection::open(&missing_dir).map(|_| ()));
    let missing = dir.join("absent.sqlite");
    o.res(
        "open.ro_missing",
        Connection::open_with_flags(&missing, OpenFlags::SQLITE_OPEN_READ_ONLY).map(|_| ()),
    );
    o.val("open.ro_missing.created", missing.exists());
    o.res(
        "open.directory",
        Connection::open(dir).and_then(|c| one::<i64>(&c, "SELECT count(*) FROM sqlite_master")),
    );
    o.res("open.nul", Connection::open("bad\0name").map(|_| ()));

    let garbage = dir.join("garbage.sqlite");
    std::fs::write(&garbage, (0..8192u32).map(|i| (i * 7 + 3) as u8).collect::<Vec<_>>()).unwrap();
    let g = Connection::open(&garbage);
    if let Err(e) = &g {
        o.err("corrupt.open", e);
    }
    if let Ok(g) = g {
        o.res("corrupt.query", one::<i64>(&g, "SELECT count(*) FROM sqlite_master"));
        o.res("corrupt.execute", g.execute("CREATE TABLE z(a)", []));
        o.res("corrupt.batch", g.execute_batch("PRAGMA journal_mode = WAL"));
        o.res("corrupt.prepare", g.prepare("SELECT 1").map(|_| ()));
        o.res("corrupt.quick_check", one::<String>(&g, "PRAGMA quick_check(1)"));
    }

    let good = dir.join("good.sqlite");
    {
        let c = Connection::open(&good).unwrap();
        c.execute_batch("PRAGMA page_size = 1024; CREATE TABLE g(a, b); CREATE INDEX gi ON g(b);")
            .unwrap();
        let tx = c.unchecked_transaction().unwrap();
        for i in 0..3000 {
            tx.execute(
                "INSERT INTO g VALUES (?1, ?2)",
                params![i, format!("value number {i} with padding")],
            )
            .unwrap();
        }
        tx.commit().unwrap();
    }
    let bytes = std::fs::read(&good).unwrap();
    let truncated = dir.join("truncated.sqlite");
    std::fs::write(&truncated, &bytes[..bytes.len() / 2]).unwrap();
    let t = Connection::open(&truncated).unwrap();
    o.res("truncated.count", one::<i64>(&t, "SELECT count(*) FROM g"));
    o.res("truncated.sum", one::<i64>(&t, "SELECT sum(a) FROM g WHERE b > ''"));
    o.res("truncated.quick_check", one::<String>(&t, "PRAGMA quick_check(1)"));
    let mut damaged = bytes.clone();
    for b in &mut damaged[1024 * 5..1024 * 9] {
        *b = 0xA5;
    }
    let damaged_path = dir.join("damaged.sqlite");
    std::fs::write(&damaged_path, &damaged).unwrap();
    let d = Connection::open(&damaged_path).unwrap();
    o.res("damaged.count", one::<i64>(&d, "SELECT count(*) FROM g"));
    o.res("damaged.scan", one::<i64>(&d, "SELECT sum(length(b)) FROM g"));
    o.res(
        "damaged.index",
        one::<i64>(&d, "SELECT count(*) FROM g WHERE b > 'value number 5'"),
    );
    o.res("damaged.insert", d.execute("INSERT INTO g VALUES (1, 'x')", []));

    let empty = dir.join("empty.sqlite");
    std::fs::write(&empty, b"").unwrap();
    let e = Connection::open(&empty).unwrap();
    o.res("empty_file.query", one::<i64>(&e, "SELECT count(*) FROM sqlite_master"));
    o.res("empty_file.create", e.execute("CREATE TABLE e(a)", []));

    let ro = dir.join("readonly.sqlite");
    std::fs::copy(&good, &ro).unwrap();
    let mut perms = std::fs::metadata(&ro).unwrap().permissions();
    perms.set_readonly(true);
    std::fs::set_permissions(&ro, perms).unwrap();
    let r = Connection::open(&ro).unwrap();
    o.res("readonly_file.is_readonly", r.is_readonly(sql::MAIN_DB));
    o.res("readonly_file.read", one::<i64>(&r, "SELECT count(*) FROM g"));
    o.res("readonly_file.write", r.execute("INSERT INTO g VALUES (1, 2)", []));
    o.res("readonly_file.batch", r.execute_batch("CREATE TABLE z(a)"));
    o.res("readonly_file.pragma_wal", r.execute_batch("PRAGMA journal_mode = WAL"));
    o.res(
        "readonly_file.tx",
        r.unchecked_transaction().and_then(|tx| tx.execute("DELETE FROM g", [])),
    );
    let rf = Connection::open_with_flags(
        &good,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX | OpenFlags::SQLITE_OPEN_URI,
    )
    .unwrap();
    o.res("ro_flags.is_readonly", rf.is_readonly(sql::MAIN_DB));
    o.res("ro_flags.write", rf.execute("UPDATE g SET a = 0", []));
    o.res("ro_flags.read", one::<i64>(&rf, "SELECT count(*) FROM g"));
    o.res("ro_flags.unknown_db", rf.is_readonly(c"nope"));
    let q = Connection::open(&good).unwrap();
    q.execute_batch("PRAGMA query_only = ON").unwrap();
    o.res("query_only.write", q.execute("DELETE FROM g", []));
    o.val("path.file", q.path().map(|p| p.replace(&o.dir, "<dir>")));
    o.res("close", q.close().map_err(|(_, e)| e));
    let uri = format!("file:{}?mode=ro", uri_path(&good));
    let u = Connection::open(&uri).unwrap();
    o.res("uri.ro.write", u.execute("DELETE FROM g", []));
    o.res("uri.ro.readonly", u.is_readonly(sql::MAIN_DB));
    let mem_uri = Connection::open("file:memdb1?mode=memory&cache=shared").unwrap();
    o.res("uri.mem", mem_uri.execute_batch("CREATE TABLE a(b)"));
    o.val("uri.mem.path", mem_uri.path());
    let mut perms = std::fs::metadata(&ro).unwrap().permissions();
    #[allow(clippy::permissions_set_readonly_false)]
    perms.set_readonly(false);
    std::fs::set_permissions(&ro, perms).unwrap();
}

fn busy(o: &mut Out, dir: &Path) {
    let path = dir.join("busy.sqlite");
    let a = Connection::open(&path).unwrap();
    a.busy_timeout(Duration::from_millis(40)).unwrap();
    a.execute_batch("CREATE TABLE b(v); INSERT INTO b VALUES (1);").unwrap();
    let b = Connection::open(&path).unwrap();
    b.busy_timeout(Duration::from_millis(30)).unwrap();
    o.res("busy.timeout_pragma", one::<i64>(&b, "PRAGMA busy_timeout"));
    a.execute_batch("BEGIN IMMEDIATE; INSERT INTO b VALUES (2);").unwrap();
    o.res("busy.write", b.execute("INSERT INTO b VALUES (3)", []));
    o.res("busy.begin_immediate", b.execute_batch("BEGIN IMMEDIATE"));
    o.res("busy.read_during_reserved", one::<i64>(&b, "SELECT count(*) FROM b"));
    o.res(
        "busy.tx",
        b.unchecked_transaction()
            .and_then(|tx| tx.execute("INSERT INTO b VALUES (4)", [])),
    );
    o.val("busy.b_autocommit", b.is_autocommit());
    a.execute_batch("COMMIT").unwrap();
    b.busy_timeout(Duration::from_millis(0)).unwrap();
    o.res("busy.zero_timeout_pragma", one::<i64>(&b, "PRAGMA busy_timeout"));
    let mut reader = b.prepare("SELECT v FROM b").unwrap();
    let mut rows = reader.query([]).unwrap();
    let _ = rows.next().unwrap();
    o.res("busy.commit_while_reader", a.execute("INSERT INTO b VALUES (5)", []));
    drop(rows);
    o.res("busy.after_reader", a.execute("INSERT INTO b VALUES (6)", []));

    let wal = dir.join("wal.sqlite");
    let w1 = Connection::open(&wal).unwrap();
    o.res(
        "wal.mode",
        w1.query_row("PRAGMA journal_mode = WAL", [], |r| r.get::<_, String>(0)),
    );
    w1.execute_batch("CREATE TABLE w(v); INSERT INTO w VALUES (1);")
        .unwrap();
    let w2 = Connection::open(&wal).unwrap();
    w2.busy_timeout(Duration::from_millis(20)).unwrap();
    w1.execute_batch("BEGIN IMMEDIATE; INSERT INTO w VALUES (2);").unwrap();
    o.res("wal.write_busy", w2.execute("INSERT INTO w VALUES (3)", []));
    o.res("wal.read_snapshot", one::<i64>(&w2, "SELECT count(*) FROM w"));
    w1.execute_batch("COMMIT").unwrap();
    o.res("wal.after_commit", one::<i64>(&w2, "SELECT count(*) FROM w"));
    let tx = w2.unchecked_transaction().unwrap();
    o.res(
        "wal.snapshot_read",
        tx.query_row("SELECT count(*) FROM w", [], |r| r.get::<_, i64>(0)),
    );
    w1.execute("INSERT INTO w VALUES (4)", []).unwrap();
    o.res("wal.stale_upgrade", tx.execute("INSERT INTO w VALUES (5)", []));
    drop(tx);
    o.res(
        "wal.checkpoint",
        w1.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |r| {
            Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?))
        }),
    );
}

fn misc(o: &mut Out) {
    let c = Connection::open_in_memory().unwrap();
    o.val("misc.path_mem", c.path());
    c.execute_batch("CREATE TABLE k(id INTEGER PRIMARY KEY AUTOINCREMENT, v)")
        .unwrap();
    o.res("misc.insert", c.execute("INSERT INTO k(v) VALUES (1)", []));
    o.val("misc.rowid", c.last_insert_rowid());
    o.res(
        "misc.insert_explicit",
        c.execute("INSERT INTO k(id, v) VALUES (1000, 1)", []),
    );
    o.val("misc.rowid2", c.last_insert_rowid());
    o.res(
        "misc.failed_insert",
        c.execute("INSERT INTO k(id, v) VALUES (1000, 1)", []),
    );
    o.val("misc.rowid_after_fail", c.last_insert_rowid());
    o.res(
        "misc.batch_rows",
        c.execute_batch("SELECT 1; SELECT 2; INSERT INTO k(v) VALUES (2);"),
    );
    o.res(
        "misc.batch_err_mid",
        c.execute_batch("INSERT INTO k(v) VALUES (3); SELEC; INSERT INTO k(v) VALUES (4);"),
    );
    o.res("misc.count", one::<i64>(&c, "SELECT count(*) FROM k"));
    o.res("misc.batch_empty", c.execute_batch(""));
    o.res("misc.batch_ws", c.execute_batch("  ;  ; "));
    o.res("misc.batch_trailing", c.execute_batch("SELECT 1; -- trailing"));
    o.res("misc.nul_in_sql", c.execute("SELECT 1\0", []));
    o.res(
        "misc.unicode_ident",
        c.execute_batch("CREATE TABLE \"ünï\"(\"çol\"); INSERT INTO \"ünï\" VALUES ('ö');"),
    );
    let names = c
        .prepare("SELECT \"çol\" AS \"Çol ☃\", 1 AS dup, 2 AS dup FROM \"ünï\"")
        .map(|s| s.column_names().map(str::to_owned).collect::<Vec<_>>());
    o.res("misc.column_names", names);
    o.res(
        "misc.dup_by_name",
        c.query_row("SELECT 1 AS dup, 2 AS DUP", [], |r| r.get::<_, i64>("dup")),
    );
    o.val(
        "misc.errors",
        [
            sql::Error::QueryReturnedNoRows.to_string(),
            sql::Error::ExecuteReturnedResults.to_string(),
            sql::Error::InvalidColumnIndex(3).to_string(),
            sql::Error::InvalidParameterCount(1, 2).to_string(),
            sql::Error::StatementChangedRows(0).to_string(),
            sql::Error::SqliteFailure(sql::ffi::Error::new(13), None).to_string(),
            sql::Error::SqliteFailure(sql::ffi::Error::new(13), Some("database or disk is full".into())).to_string(),
            sql::Error::SqliteFailure(sql::ffi::Error::new(1555), None).to_string(),
            sql::Error::SqliteFailure(sql::ffi::Error::new(99999), None).to_string(),
            format!("{:?}", sql::ffi::Error::new(5)),
            format!("{:?}", sql::ffi::Error::new(778)),
            format!(
                "{:?}",
                sql::Error::FromSqlConversionFailure(1, Type::Text, Box::new(std::fmt::Error))
            ),
            sql::Error::FromSqlConversionFailure(1, Type::Text, Box::new(std::fmt::Error)).to_string(),
            sql::Error::ToSqlConversionFailure(Box::new(std::fmt::Error)).to_string(),
        ],
    );
    let codes: Vec<String> = [
        0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20, 21, 22, 23, 24, 25, 26, 27, 28, 100,
        101, 261, 517, 2067, 3850,
    ]
    .iter()
    .map(|&code| {
        let e = sql::ffi::Error::new(code);
        format!("{code}:{:?}:{e}", e.code)
    })
    .collect();
    o.val("misc.codes", codes);
    let matches = |e: &sql::Error| match e {
        sql::Error::SqliteFailure(f, _) => format!("failure {:?} {}", f.code, f.extended_code),
        sql::Error::SqlInputError { error, offset, .. } => format!("input {:?} {offset}", error.code),
        other => format!("other {other}"),
    };
    let e = c.execute("INSERT INTO k(id, v) VALUES (1000, 1)", []).unwrap_err();
    o.put("misc.match_constraint", &matches(&e));
    o.val(
        "misc.is_constraint",
        matches!(&e, sql::Error::SqliteFailure(f, _) if f.code == sql::ErrorCode::ConstraintViolation),
    );
    let e = c.execute("SELEC", []).unwrap_err();
    o.put("misc.match_syntax", &matches(&e));
}

fn interrupt(o: &mut Out) {
    let c = Connection::open_in_memory().unwrap();
    let handle = c.get_interrupt_handle();
    handle.interrupt();
    o.res("interrupt.before_start", one::<i64>(&c, "SELECT 1"));
    let worker = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(50));
        handle.interrupt();
        handle
    });
    let r = one::<i64>(
        &c,
        "WITH RECURSIVE n(v) AS (SELECT 1 UNION ALL SELECT v + 1 FROM n) SELECT count(*) FROM n",
    );
    o.res("interrupt.long_query", r);
    let handle = worker.join().unwrap();
    o.res("interrupt.after", one::<i64>(&c, "SELECT 2"));
    drop(c);
    handle.interrupt();
    o.put("interrupt.after_close", "no crash");
}

/// A path as the path part of a SQLite `file:` URI: forward slashes, and on Windows no verbatim `\\?\` prefix and
/// a leading `/` before the drive letter.
fn uri_path(path: &Path) -> String {
    let text = path.display().to_string();
    if !cfg!(windows) {
        return text;
    }
    let text = text.strip_prefix(r"\\?\").unwrap_or(&text).replace('\\', "/");
    if text.as_bytes().get(1) == Some(&b':') {
        format!("/{text}")
    } else {
        text
    }
}
