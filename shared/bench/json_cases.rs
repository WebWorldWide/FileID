// Shared by new_json.rs and old_json.rs: each defines `json` (the crate under test) and the `Plan`/`Move` mirror of the
// engine's `restructurePlan` payload, so both sides run identical cases.

use bench_util::{CountingAlloc, load_average, quantile, record};
use std::hint::black_box;
use std::time::Instant;

use crate::{Move, Plan, json};

const CORPUS: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../test-corpus/json-wire");

fn corpus(name: &str, target_bytes: usize) -> Vec<String> {
    let text = std::fs::read_to_string(format!("{CORPUS}/{name}.ndjson")).unwrap();
    let base: Vec<&str> = text.lines().filter(|line| json::from_str::<json::Value>(line).is_ok()).collect();
    let (mut out, mut bytes) = (Vec::new(), 0);
    while bytes < target_bytes {
        for line in &base {
            bytes += line.len() + 1;
            out.push((*line).to_owned());
        }
    }
    out
}

fn plan(count: usize) -> Plan {
    let mut rng = bench_util::Rng(7);
    let moves = (0..count)
        .map(|i| {
            let day = 1 + rng.next_u64() % 28;
            Move {
                file_id: i as i64 + 1,
                source: format!("/Users/someone/Pictures/DCIM/100MSDCF/DSC{i:05}.JPG"),
                destination: format!("/Users/someone/Pictures/Photos/2026/2026-10-{day:02}/DSC{i:05}.JPG"),
                category: format!("2026-10-{day:02}"),
                tier: "Junk".into(),
                confidence: "auto".into(),
                reason: format!("One of {} photos taken on Oct {day}, 2026; kept together as an event.", 2 + rng.next_u64() % 40),
                content_hash: format!("{:016x}{:016x}{:016x}{:016x}", rng.next_u64(), rng.next_u64(), rng.next_u64(), rng.next_u64()),
                size_bytes: rng.next_u64() % 40_000_000,
                file_ref: Some(rng.next_u64() >> 20),
                modified_at: 1_796_748_428.0 + (rng.next_u64() % 10_000_000) as f64 / 1e4,
            }
        })
        .collect();
    Plan { library_root: "/Users/someone/Pictures".into(), moves }
}

fn rate(bytes: usize, mut work: impl FnMut() -> usize) -> f64 {
    let mut rates = Vec::new();
    for _ in 0..11 {
        let start = Instant::now();
        black_box(work());
        rates.push(bytes as f64 / start.elapsed().as_secs_f64() / 1e6);
    }
    quantile(&rates, 0.5)
}

pub fn main(impl_name: &str) {
    let load = load_average();
    for (name, file, target) in [("events", "events", 16 << 20), ("stored", "stored", 8 << 20), ("commands", "commands", 8 << 20)] {
        let lines = corpus(file, target);
        let bytes: usize = lines.iter().map(|line| line.len() + 1).sum();
        let parse = rate(bytes, || lines.iter().map(|line| json::from_str::<json::Value>(line).unwrap()).count());
        let values: Vec<json::Value> = lines.iter().map(|line| json::from_str(line).unwrap()).collect();
        let mut buf = Vec::with_capacity(1 << 20);
        let write = rate(bytes, || {
            values.iter().map(|value| {
                buf.clear();
                json::to_writer(&mut buf, value).unwrap();
                buf.len()
            }).sum()
        });
        drop(values);
        CountingAlloc::enable();
        let held: Vec<json::Value> = lines.iter().map(|line| json::from_str(line).unwrap()).collect();
        let peak = CountingAlloc::peak();
        CountingAlloc::disable();
        drop(held);
        record!("impl" => impl_name, "case" => name, "parse_mb_s" => parse, "write_mb_s" => write, "bytes" => bytes, "value_heap_bytes" => peak, "runs" => 11, "load_start" => load, "load_end" => load_average());
    }
    let plan = plan(50_000);
    let text = json::to_string(&plan).unwrap();
    let bytes = text.len();
    let decode = rate(bytes, || json::from_str::<Plan>(&text).unwrap().moves.len());
    let mut buf = Vec::with_capacity(bytes);
    let encode = rate(bytes, || {
        buf.clear();
        json::to_writer(&mut buf, &plan).unwrap();
        buf.len()
    });
    CountingAlloc::enable();
    let held: Plan = json::from_str(&text).unwrap();
    let peak = CountingAlloc::peak();
    CountingAlloc::disable();
    drop(held);
    record!("impl" => impl_name, "case" => "restructure_plan_50k", "parse_mb_s" => decode, "write_mb_s" => encode, "bytes" => bytes, "typed_heap_bytes" => peak, "runs" => 11, "load_start" => load, "load_end" => load_average());
}
