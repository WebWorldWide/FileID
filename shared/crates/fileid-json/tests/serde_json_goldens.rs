//! Goldens captured from serde_json 1.0.157 (`tests/data/*.tsv`): what it parses, how it re-serializes, the error
//! text it gives for malformed input, and how it prints floats.

use fileid_json::{Value, from_str, to_string};

fn rows(text: &str) -> impl Iterator<Item = (&str, &str)> {
    text.lines()
        .filter(|line| !line.starts_with('#'))
        .map(|line| line.split_once('\t').expect("two columns"))
}

#[test]
fn parse_and_reserialize_match_serde_json() {
    let (mut failures, mut misrounded) = (Vec::new(), 0);
    for (input, expected) in rows(include_str!("data/parse.tsv")) {
        let input: String = from_str(input).unwrap();
        let actual = match from_str::<Value>(&input) {
            Ok(value) => format!("OK {}", to_string(&value).unwrap()),
            Err(error) => format!("ERR {error}"),
        };
        if actual == expected {
            continue;
        }
        // serde_json's default float parser can be one unit in the last place off; ours is correctly rounded, so a
        // float written by serde_json (shortest round-trip text) reads back as exactly the value that was written.
        let exact = input.trim().parse::<f64>().ok().filter(|f| f.is_finite());
        if let (Some(exact), Some(theirs)) = (exact, expected.strip_prefix("OK ")) {
            let theirs: f64 = theirs.parse().unwrap();
            let ulps = exact.to_bits().abs_diff(theirs.to_bits());
            if actual == format!("OK {}", to_string(&exact).unwrap()) && ulps == 1 {
                misrounded += 1;
                continue;
            }
        }
        failures.push(format!("{input:?}\n  serde_json: {expected}\n  ours:       {actual}"));
    }
    assert!(
        failures.is_empty(),
        "{} mismatches:\n{}",
        failures.len(),
        failures.join("\n")
    );
    assert_eq!(misrounded, 7, "cases where serde_json's float parse is one ulp off");
}

#[test]
fn f64_text_matches_serde_json() {
    let mut failures = Vec::new();
    for (bits, expected) in rows(include_str!("data/f64.tsv")) {
        let value = f64::from_bits(u64::from_str_radix(bits, 16).unwrap());
        let actual = to_string(&value).unwrap();
        if actual != expected {
            failures.push(format!("{value:e}: serde_json {expected}, ours {actual}"));
        }
        if value.is_finite() {
            assert_eq!(
                from_str::<f64>(&actual).unwrap().to_bits(),
                value.to_bits(),
                "{actual} round trip"
            );
        }
    }
    assert!(
        failures.is_empty(),
        "{} mismatches:\n{}",
        failures.len(),
        failures.join("\n")
    );
}

#[test]
fn f32_text_matches_serde_json() {
    let mut failures = Vec::new();
    for (bits, expected) in rows(include_str!("data/f32.tsv")) {
        let value = f32::from_bits(u32::from_str_radix(bits, 16).unwrap());
        let actual = to_string(&value).unwrap();
        if actual != expected {
            failures.push(format!("{value:e}: serde_json {expected}, ours {actual}"));
        }
        assert_eq!(
            from_str::<f32>(&actual).unwrap().to_bits(),
            value.to_bits(),
            "{actual} round trip"
        );
    }
    assert!(
        failures.is_empty(),
        "{} mismatches:\n{}",
        failures.len(),
        failures.join("\n")
    );
}
