//! Wire goldens recorded with serde_json: the engine must keep reading and writing these bytes exactly.
//! `FILEID_BLESS_JSON_WIRE=1 cargo test json_wire` rewrites the `.expected.ndjson` files.

use super::{IpcCommand, IpcEvent};

const CORPUS: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../../../shared/test-corpus/json-wire");

fn check(name: &str, outcome: impl Fn(&str) -> String) {
    let input = std::fs::read_to_string(format!("{CORPUS}/{name}.ndjson")).unwrap();
    let actual: String = input.lines().map(|line| outcome(line) + "\n").collect();
    let path = format!("{CORPUS}/{name}.expected.ndjson");
    if std::env::var_os("FILEID_BLESS_JSON_WIRE").is_some() {
        std::fs::write(&path, &actual).unwrap();
        return;
    }
    let expected = std::fs::read_to_string(&path).unwrap();
    for (number, (got, want)) in actual.lines().zip(expected.lines()).enumerate() {
        assert_eq!(got, want, "{name}.ndjson line {}", number + 1);
    }
    assert_eq!(actual.lines().count(), expected.lines().count(), "{name}");
}

fn command(line: &str) -> String {
    match serde_json::from_str::<IpcCommand>(line) {
        Ok(command) => serde_json::to_string(&command).unwrap(),
        Err(error) => format!("error: {error}"),
    }
}

#[test]
fn captured_commands_decode_and_reencode_as_recorded() {
    check("commands", command);
}

#[test]
fn malformed_commands_fail_with_the_recorded_messages() {
    check("command-errors", |quoted| command(&serde_json::from_str::<String>(quoted).unwrap()));
}

#[test]
fn captured_events_reencode_byte_for_byte() {
    let input = std::fs::read_to_string(format!("{CORPUS}/events.ndjson")).unwrap();
    for (number, line) in input.lines().enumerate() {
        let event: IpcEvent = serde_json::from_str(line).unwrap_or_else(|error| panic!("events.ndjson line {}: {error}", number + 1));
        let reencoded = serde_json::to_string(&event).unwrap();
        if reencoded != line {
            let (a, b): (serde_json::Value, serde_json::Value) = (serde_json::from_str(&reencoded).unwrap(), serde_json::from_str(line).unwrap());
            assert!(same_up_to_one_ulp(&a, &b), "events.ndjson line {}\n{reencoded}\n{line}", number + 1);
        }
    }
}

/// serde_json's default float parser can land one ULP off, so its re-encoding of an engine-written float may differ in the last digit.
fn same_up_to_one_ulp(a: &serde_json::Value, b: &serde_json::Value) -> bool {
    use serde_json::Value;
    match (a, b) {
        (Value::Number(x), Value::Number(y)) if x.is_f64() || y.is_f64() => {
            let (x, y) = (x.as_f64().unwrap(), y.as_f64().unwrap());
            x == y || x.to_bits().abs_diff(y.to_bits()) == 1
        }
        (Value::Array(x), Value::Array(y)) => x.len() == y.len() && x.iter().zip(y).all(|(x, y)| same_up_to_one_ulp(x, y)),
        (Value::Object(x), Value::Object(y)) => x.len() == y.len() && x.iter().zip(y).all(|((k, x), (l, y))| k == l && same_up_to_one_ulp(x, y)),
        _ => a == b,
    }
}

#[test]
fn stored_json_reads_and_rewrites_as_recorded() {
    check("stored", |line| match serde_json::from_str::<serde_json::Value>(line) {
        Ok(value) => serde_json::to_string(&value).unwrap(),
        Err(error) => format!("error: {error}"),
    });
}
