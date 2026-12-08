use fileid_json::{
    Map, Number, Value, from_slice, from_str, from_value, json, object, to_string, to_string_pretty, to_value, to_vec,
};
use std::collections::HashMap;

#[test]
fn json_macro_builds_trees() {
    let name = String::from("Ada");
    let tags = vec!["x", "y"];
    let missing: Option<u32> = None;
    let key = "dynamic";
    let value = json!({
        "name": name,
        "tags": tags,
        "nested": {"a": [1, -2, 3.5, null, true, false, {"deep": []}], "b": {}},
        "missing": missing,
        key: 1 + 2,
        (format!("{}-{}", "computed", 1)): "v",
        "last": [name.len(), name.as_str()]
    });
    assert_eq!(
        value.to_string(),
        r#"{"computed-1":"v","dynamic":3,"last":[3,"Ada"],"missing":null,"name":"Ada","nested":{"a":[1,-2,3.5,null,true,false,{"deep":[]}],"b":{}},"tags":["x","y"]}"#
    );
    assert_eq!(json!(null), Value::Null);
    assert_eq!(json!([]), Value::Array(vec![]));
    assert_eq!(json!({}), Value::Object(Map::new()));
    assert_eq!(json!(f64::NAN), Value::Null);
    assert_eq!(json!([1, 2,]), json!([1, 2]));
    assert_eq!(json!({"a": 1,}), json!({"a": 1}));
    assert_eq!(json!(0.1f32).to_string(), "0.10000000149011612");
}

#[test]
fn value_access() {
    let mut value = json!({"a": {"b": [10, {"c": "d"}]}, "n": -5, "f": 2.5, "u": 18446744073709551615u64, "t": true});
    assert_eq!(value["a"]["b"][0], 10);
    assert_eq!(value["a"]["b"][1]["c"], "d");
    assert_eq!(value["missing"]["deeper"], Value::Null);
    assert_eq!(value["a"]["b"][9], Value::Null);
    assert_eq!(value.pointer("/a/b/1/c").and_then(Value::as_str), Some("d"));
    assert_eq!(value.pointer("/a/b/01"), None);
    assert_eq!(value.pointer(""), Some(&value));
    assert_eq!(value["n"].as_i64(), Some(-5));
    assert_eq!(value["n"].as_u64(), None);
    assert_eq!(value["u"].as_u64(), Some(u64::MAX));
    assert_eq!(value["u"].as_i64(), None);
    assert_eq!(value["f"].as_f64(), Some(2.5));
    assert_eq!(value["n"].as_f64(), Some(-5.0));
    assert!(value["t"].as_bool().unwrap());
    assert!(value["f"].is_f64() && value["n"].is_i64() && value["u"].is_u64());
    value["new"] = json!([1]);
    value["a"]["b"][0] = json!("x");
    *value.pointer_mut("/a/b/1/c").unwrap() = json!(null);
    assert_eq!(value["new"], json!([1]));
    assert_eq!(value["a"]["b"], json!(["x", {"c": null}]));
    let taken = value["new"].take();
    assert_eq!(taken, json!([1]));
    assert!(value["new"].is_null());
    let mut fresh = Value::Null;
    fresh["k"] = json!(1);
    assert_eq!(fresh, json!({"k": 1}));
    assert_eq!(json!(1), json!(1));
    assert_ne!(json!(1), json!(1.0));
    assert_eq!(Value::from(1.5), json!(1.5));
    assert_eq!(Value::from(f64::INFINITY), Value::Null);
    assert_eq!(Number::from_f64(f64::NAN), None);
    assert_eq!(value.get("t"), Some(&Value::Bool(true)));
    let collected: Value = vec![1, 2].into_iter().collect();
    assert_eq!(collected, json!([1, 2]));
}

#[test]
fn value_parse_and_print() {
    let value: Value = r#" {"b": [1, 2.0, "xé"], "a": null} "#.parse().unwrap();
    assert_eq!(value.to_string(), r#"{"a":null,"b":[1,2.0,"xé"]}"#);
    assert_eq!(
        format!("{value:#}"),
        "{\n  \"a\": null,\n  \"b\": [\n    1,\n    2.0,\n    \"xé\"\n  ]\n}"
    );
    for line in include_str!("data/pretty.tsv")
        .lines()
        .filter(|line| !line.starts_with('#'))
    {
        let (input, expected) = line.split_once('\t').unwrap();
        let expected: String = from_str(expected).unwrap();
        let value: Value = from_str(input).unwrap();
        assert_eq!(to_string_pretty(&value).unwrap(), expected);
        assert_eq!(format!("{value:#}"), expected);
    }
}

#[test]
fn errors_from_slice_and_value() {
    let error = from_slice::<Value>(b"[\"a\xff\"]").unwrap_err();
    assert_eq!(error.to_string(), "invalid unicode code point at line 1 column 4");
    let error = from_value::<u8>(json!(300)).unwrap_err();
    assert_eq!(error.to_string(), "invalid value: integer `300`, expected u8");
    assert_eq!(error.line(), 0);
    assert!(from_str::<Value>("[1,").unwrap_err().is_eof());
    let io: std::io::Error = from_str::<Value>("x").unwrap_err().into();
    assert_eq!(io.kind(), std::io::ErrorKind::InvalidData);
}

#[derive(Debug, PartialEq)]
struct Report<'a> {
    command: &'static str,
    items: &'a [u32],
    note: Option<&'a str>,
}

object!(ser Report<'a> {
    command: "command",
    items: "items",
    note: "note" [skip = Option::is_none],
});

#[derive(Debug, Default, PartialEq)]
struct Empty {}

object!(Empty {});

#[test]
fn ser_only_with_lifetimes_and_empty_structs() {
    let items = [1, 2];
    let report = Report {
        command: "plan",
        items: &items,
        note: None,
    };
    assert_eq!(to_string(&report).unwrap(), r#"{"command":"plan","items":[1,2]}"#);
    assert_eq!(to_value(&report).unwrap(), json!({"command": "plan", "items": [1, 2]}));
    assert_eq!(to_string(&Empty {}).unwrap(), "{}");
    assert_eq!(from_str::<Empty>(r#"{"ignored":[1,{"x":2}]}"#).unwrap(), Empty {});
}

#[test]
fn maps_sets_and_tuples() {
    let mut map = HashMap::new();
    map.insert(3u32, vec!["a".to_string()]);
    assert_eq!(to_string(&map).unwrap(), r#"{"3":["a"]}"#);
    let back: HashMap<u32, Vec<String>> = from_str(r#"{"3":["a"]}"#).unwrap();
    assert_eq!(back, map);
    let pair: (i64, String, bool) = from_str(r#"[1,"x",true]"#).unwrap();
    assert_eq!(pair, (1, "x".into(), true));
    assert_eq!(to_vec(&pair).unwrap(), br#"[1,"x",true]"#);
    let nested: Vec<Option<[f32; 2]>> = from_str("[null,[1,2.5]]").unwrap();
    assert_eq!(nested, vec![None, Some([1.0, 2.5])]);
    assert_eq!(to_string(&nested).unwrap(), "[null,[1.0,2.5]]");
}

#[test]
fn strings_escape_like_serde_json() {
    let text = "q\"b\\n\n r\r t\t \u{8}\u{c}\u{1}\u{1f}\u{7f}é\u{2028}😀/";
    let written = to_string(text).unwrap();
    assert_eq!(
        written,
        "\"q\\\"b\\\\n\\n r\\r t\\t \\b\\f\\u0001\\u001f\u{7f}é\u{2028}😀/\""
    );
    assert_eq!(from_str::<String>(&written).unwrap(), text);
    let long = "x".repeat(1000) + "\"" + &"y".repeat(1000);
    assert_eq!(from_str::<String>(&to_string(&long).unwrap()).unwrap(), long);
}

#[test]
fn integers_at_the_edges() {
    for n in [0i64, 1, -1, 9, 10, 99, 100, 12345, i64::MIN, i64::MAX] {
        assert_eq!(to_string(&n).unwrap(), n.to_string());
        assert_eq!(from_str::<i64>(&n.to_string()).unwrap(), n);
    }
    assert_eq!(to_string(&u64::MAX).unwrap(), u64::MAX.to_string());
    assert_eq!(from_str::<u64>("18446744073709551615").unwrap(), u64::MAX);
    assert_eq!(
        from_str::<u64>("18446744073709551616").unwrap_err().to_string(),
        "invalid type: floating point `1.8446744073709552e+19`, expected u64 at line 1 column 20"
    );
    assert_eq!(from_str::<f64>("12").unwrap(), 12.0);
    assert_eq!(from_str::<i16>("-32768").unwrap(), i16::MIN);
}
