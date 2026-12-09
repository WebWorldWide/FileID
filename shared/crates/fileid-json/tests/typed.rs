//! Typed decoding against goldens from serde_json 1.0.157 with serde_derive (`tests/data/typed.tsv`): the same
//! structs, declared here with `object!` and friends, must accept, default, reject and re-serialize alike.

use fileid_json::{FromJson, ToJson, from_str, object, string_enum, tagged_union, to_string};
use std::collections::BTreeMap;

#[derive(Debug, Default)]
struct Item {
    id: i64,
    name: String,
    note: Option<String>,
    tags: Vec<String>,
    score: f64,
    small: u8,
    flag: bool,
    maybe: Option<u32>,
    hidden: bool,
}

fn is_false(b: &bool) -> bool {
    !*b
}

object!(Item {
    id: "id",
    name: "name",
    note: "note" [default, skip = Option::is_none],
    tags: "tags" [default],
    score: "score",
    small: "small",
    flag: "flag",
    maybe: "maybe",
    hidden: "renamedKey" [default, skip = is_false],
});

#[derive(Debug)]
struct Strict {
    a: u32,
    b: Vec<u64>,
}

object!(Strict [deny_unknown_fields] {
    a: "a",
    b: "b" [default],
});

#[derive(Debug)]
enum Kind {
    Alpha,
    BetaGamma,
}

string_enum!(Kind { Alpha = "alpha", BetaGamma = "betaGamma" });

#[derive(Debug)]
enum Cmd {
    Start(Item),
    Stop(Strict),
}

tagged_union!(Cmd { Start = "start", Stop = "stop" });

#[derive(Debug)]
struct Holder {
    kind: Kind,
    cmd: Cmd,
    pair: (i32, String),
    arr: [u8; 3],
    map: BTreeMap<String, i32>,
    imap: BTreeMap<i64, bool>,
    f: f32,
}

object!(Holder {
    kind: "kind",
    cmd: "cmd",
    pair: "pair",
    arr: "arr",
    map: "map",
    imap: "imap",
    f: "f",
});

#[derive(Debug, PartialEq)]
struct Defaults {
    measure: String,
    count: u32,
    extra: Option<String>,
}

impl Default for Defaults {
    fn default() -> Self {
        Self {
            measure: "list".into(),
            count: 7,
            extra: None,
        }
    }
}

object!(Defaults [default] {
    measure: "measure",
    count: "count" [default],
    extra: "extra",
});

fn round_trip<T: FromJson + ToJson>(body: &str) -> String {
    match from_str::<T>(body) {
        Ok(value) => format!("OK {}", to_string(&value).unwrap()),
        Err(error) => format!("ERR {error}"),
    }
}

/// Where we knowingly differ: serde_derive also accepts a struct as a positional array, which nothing FileID reads
/// or writes uses; two errors carry a position serde_json leaves out or puts on the key's opening quote.
const KNOWN: &[(&str, &str)] = &[
    (
        "Item []",
        "ERR invalid type: sequence, expected struct Item at line 1 column 0",
    ),
    (
        "Cmd \"stop\"",
        "ERR invalid type: unit variant, expected newtype variant at line 1 column 6",
    ),
    (
        r#"Holder {"kind":"alpha","cmd":{"stop":{"a":1}},"pair":[1,"x"],"arr":[1,2,3],"map":{},"imap":{"x":true},"f":0}"#,
        "ERR invalid value: expected key to be a number in quotes at line 1 column 88",
    ),
];

#[test]
fn typed_decoding_matches_serde() {
    let mut failures = Vec::new();
    for line in include_str!("data/typed.tsv")
        .lines()
        .filter(|line| !line.starts_with('#'))
    {
        let (input, expected) = line.split_once('\t').unwrap();
        let input: String = from_str(input).unwrap();
        let (ty, body) = input.split_once(' ').unwrap();
        let actual = match ty {
            "Item" => round_trip::<Item>(body),
            "Strict" => round_trip::<Strict>(body),
            "Kind" => round_trip::<Kind>(body),
            "Cmd" => round_trip::<Cmd>(body),
            "Holder" => round_trip::<Holder>(body),
            "Defaults" => round_trip::<Defaults>(body),
            "VecU32" => round_trip::<Vec<u32>>(body),
            "I8" => round_trip::<i8>(body),
            "String" => round_trip::<String>(body),
            "OptBool" => round_trip::<Option<bool>>(body),
            "Char" => round_trip::<char>(body),
            other => panic!("{other}"),
        };
        if actual == expected || KNOWN.contains(&(input.as_str(), actual.as_str())) {
            continue;
        }
        failures.push(format!("{input}\n  serde: {expected}\n  ours:  {actual}"));
    }
    assert!(
        failures.is_empty(),
        "{} mismatches:\n{}",
        failures.len(),
        failures.join("\n")
    );
}

#[test]
fn container_default_uses_the_struct_default() {
    let decoded: Defaults = from_str("{}").unwrap();
    assert_eq!(
        decoded,
        Defaults {
            measure: "list".into(),
            count: 0,
            extra: None
        }
    );
}
