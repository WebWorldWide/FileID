//! Deterministic generation and mutation: no input may panic, accepted input must re-serialize to text that parses
//! back to the same tree, and the skipping path must accept exactly what the tree path accepts.

use fileid_json::{Map, Value, from_slice, from_str, object, to_string, to_string_pretty};

struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    fn below(&mut self, n: usize) -> usize {
        (self.next() % n.max(1) as u64) as usize
    }
}

fn random_string(rng: &mut Rng) -> String {
    const POOL: &[char] = &[
        'a', 'Z', '0', ' ', '"', '\\', '/', '\n', '\t', '\u{1}', '\u{7f}', 'é', '中', '😀', '\u{2028}', '{', '[',
    ];
    (0..rng.below(12)).map(|_| POOL[rng.below(POOL.len())]).collect()
}

fn random_value(rng: &mut Rng, depth: usize) -> Value {
    match rng.below(if depth > 5 { 5 } else { 8 }) {
        0 => Value::Null,
        1 => Value::Bool(rng.below(2) == 1),
        2 => Value::from(rng.next() as i64 >> rng.below(64)),
        3 => Value::from(f64::from_bits(rng.next())),
        4 => Value::String(random_string(rng)),
        5 | 6 => Value::Array((0..rng.below(5)).map(|_| random_value(rng, depth + 1)).collect()),
        _ => Value::Object(
            (0..rng.below(5))
                .map(|_| (random_string(rng), random_value(rng, depth + 1)))
                .collect::<Map>(),
        ),
    }
}

#[derive(Debug)]
struct Shell {}

object!(de Shell {});

fn mutate(bytes: &mut Vec<u8>, rng: &mut Rng) {
    const SPECIAL: &[u8] = b"{}[]\",:\\u0123456789eE+-.tfn \n\x00\xff\xc3";
    for _ in 0..1 + rng.below(4) {
        let len = bytes.len().max(1);
        match rng.below(6) {
            0 if !bytes.is_empty() => {
                let at = rng.below(len).min(bytes.len() - 1);
                bytes[at] = SPECIAL[rng.below(SPECIAL.len())];
            }
            1 => bytes.insert(rng.below(len).min(bytes.len()), SPECIAL[rng.below(SPECIAL.len())]),
            2 => bytes.truncate(rng.below(len)),
            3 if !bytes.is_empty() => {
                let at = rng.below(bytes.len());
                bytes.remove(at);
            }
            4 if !bytes.is_empty() => {
                let at = rng.below(bytes.len());
                bytes[at] ^= 1 << rng.below(8);
            }
            _ => {
                let at = rng.below(len).min(bytes.len());
                let stop = (at + rng.below(16)).min(bytes.len());
                let chunk = bytes[at..stop].to_vec();
                bytes.splice(at..at, chunk);
            }
        }
    }
}

#[test]
fn generated_values_round_trip() {
    let mut rng = Rng(0x9E37_79B9_7F4A_7C15);
    for _ in 0..3000 {
        let value = random_value(&mut rng, 0);
        let text = to_string(&value).unwrap();
        assert_eq!(from_str::<Value>(&text).unwrap(), value, "{text}");
        assert_eq!(from_str::<Value>(&to_string_pretty(&value).unwrap()).unwrap(), value);
    }
}

#[test]
fn mutated_input_never_panics_and_paths_agree() {
    let mut rng = Rng(0x2545_F491_4F6C_DD1D);
    let mut accepted = 0;
    for round in 0..40_000 {
        let mut object = Map::new();
        object.insert("k".into(), random_value(&mut rng, 0));
        let mut bytes = to_string(&Value::Object(object)).unwrap().into_bytes();
        if round % 3 == 0 {
            bytes = to_string_pretty(&from_slice::<Value>(&bytes).unwrap())
                .unwrap()
                .into_bytes();
        }
        mutate(&mut bytes, &mut rng);
        let tree = from_slice::<Value>(&bytes);
        if let Ok(value) = &tree {
            accepted += 1;
            let again = to_string(value).unwrap();
            assert_eq!(&from_str::<Value>(&again).unwrap(), value);
            assert_eq!(to_string(&from_str::<Value>(&again).unwrap()).unwrap(), again);
        }
        let skipped = from_slice::<Shell>(&bytes);
        let lone_surrogates_possible = bytes.windows(2).any(|w| w == b"\\u");
        let is_object = matches!(tree, Ok(Value::Object(_)));
        let out_of_range = tree
            .as_ref()
            .is_err_and(|error| error.to_string().starts_with("number out of range"));
        if !lone_surrogates_possible && !out_of_range {
            assert_eq!(skipped.is_ok(), is_object, "{:?}", String::from_utf8_lossy(&bytes));
        }
    }
    assert!(accepted > 1000, "{accepted}");
}

#[test]
fn random_bytes_never_panic() {
    let mut rng = Rng(7);
    for _ in 0..20_000 {
        const POOL: &[u8] = b"[]{}\":,0123456789-+.eEtrufalsn \\u\xff";
        let bytes: Vec<u8> = (0..rng.below(40)).map(|_| POOL[rng.below(POOL.len())]).collect();
        let _ = from_slice::<Value>(&bytes);
        let _ = from_slice::<Shell>(&bytes);
        let _ = from_slice::<Vec<(i8, String)>>(&bytes);
    }
}

#[test]
fn deep_nesting_is_refused_without_overflowing_the_stack() {
    for open in ["[", "{\"a\":", "[{\"b\":"] {
        let bomb = open.repeat(200_000);
        let error = from_str::<Value>(&bomb).unwrap_err().to_string();
        assert!(error.starts_with("recursion limit exceeded"), "{error}");
        assert!(from_str::<Shell>(&format!("{{\"x\":{bomb}")).is_err());
    }
    let ok = format!("{}{}", "[".repeat(127), "]".repeat(127));
    assert!(from_str::<Value>(&ok).is_ok());
}

#[test]
fn floats_round_trip_exactly() {
    let mut rng = Rng(99);
    for _ in 0..200_000 {
        let value = f64::from_bits(rng.next());
        if value.is_finite() {
            let text = to_string(&value).unwrap();
            assert_eq!(from_str::<f64>(&text).unwrap().to_bits(), value.to_bits(), "{text}");
        }
        let small = f32::from_bits(rng.next() as u32);
        if small.is_finite() {
            let text = to_string(&small).unwrap();
            assert_eq!(from_str::<f32>(&text).unwrap().to_bits(), small.to_bits(), "{text}");
        }
    }
}
