//! Wire goldens first recorded with serde_json 1.0.157: the engine must keep reading and writing these bytes exactly.
//! fileid-json changed two kinds of line, listed in DECISIONS.md (2026-12-08): floats serde_json re-encoded one ULP
//! off now re-encode as sent, and a struct sent as an array is refused as a sequence rather than by length.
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
    match fileid_json::from_str::<IpcCommand>(line) {
        Ok(command) => fileid_json::to_string(&command).unwrap(),
        Err(error) => format!("error: {error}"),
    }
}

#[test]
fn captured_commands_decode_and_reencode_as_recorded() {
    check("commands", command);
}

#[test]
fn malformed_commands_fail_with_the_recorded_messages() {
    check("command-errors", |quoted| command(&fileid_json::from_str::<String>(quoted).unwrap()));
}

#[test]
fn captured_events_reencode_byte_for_byte() {
    let input = std::fs::read_to_string(format!("{CORPUS}/events.ndjson")).unwrap();
    for (number, line) in input.lines().enumerate() {
        let event: IpcEvent = fileid_json::from_str(line).unwrap_or_else(|error| panic!("events.ndjson line {}: {error}", number + 1));
        assert_eq!(fileid_json::to_string(&event).unwrap(), line, "events.ndjson line {}", number + 1);
    }
}

#[test]
fn stored_json_reads_and_rewrites_as_recorded() {
    check("stored", |line| match fileid_json::from_str::<fileid_json::Value>(line) {
        Ok(value) => fileid_json::to_string(&value).unwrap(),
        Err(error) => format!("error: {error}"),
    });
}
