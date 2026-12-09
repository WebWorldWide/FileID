// Shared by every UUID benchmark binary: each defines `Id` and the adapter functions `new_v4`, `parse`,
// `write_hyphenated`, `write_simple` and `first_byte` over the implementation under test, so every side runs identical cases.

use bench_util::{load_average, peak_rss_bytes, quantile, record};
use std::hint::black_box;
use std::time::Instant;

use crate::{Id, first_byte, new_v4, parse, write_hyphenated, write_simple};

const COUNT: usize = 200_000;
const BATCHES: usize = 11;

fn ns_per_op(count: usize, mut work: impl FnMut() -> usize) -> f64 {
    black_box(work());
    let mut times = Vec::with_capacity(BATCHES);
    for _ in 0..BATCHES {
        let start = Instant::now();
        black_box(work());
        times.push(start.elapsed().as_secs_f64() * 1e9 / count as f64);
    }
    quantile(&times, 0.5)
}

fn texts(rng: &mut bench_util::Rng, form: &str) -> Vec<String> {
    (0..COUNT)
        .map(|_| {
            let hex = format!("{:016x}{:016x}", rng.next_u64(), rng.next_u64());
            let dashed = format!(
                "{}-{}-{}-{}-{}",
                &hex[..8],
                &hex[8..12],
                &hex[12..16],
                &hex[16..20],
                &hex[20..]
            );
            match form {
                "parse_hyphenated" => dashed,
                "parse_upper" => dashed.to_ascii_uppercase(),
                "parse_simple" => hex,
                "parse_braced" => format!("{{{dashed}}}"),
                "parse_urn" => format!("urn:uuid:{dashed}"),
                _ => format!("{}g", &dashed[..35]),
            }
        })
        .collect()
}

pub fn main(impl_name: &str) {
    let load = load_average();
    let emit = |case: &str, ns: f64, count: usize| {
        record!("impl" => impl_name, "case" => case, "ns_per_op" => ns, "ops" => count, "runs" => BATCHES,
            "load_start" => load, "load_end" => load_average());
    };

    emit(
        "v4",
        ns_per_op(COUNT, || {
            (0..COUNT)
                .map(|_| new_v4())
                .fold(0usize, |acc, id| acc ^ usize::from(first_byte(&black_box(id))))
        }),
        COUNT,
    );
    emit(
        "v4_to_string",
        ns_per_op(COUNT, || {
            (0..COUNT)
                .map(|_| {
                    let mut s = String::new();
                    write_hyphenated(&new_v4(), &mut s);
                    s.len()
                })
                .sum()
        }),
        COUNT,
    );

    let mut rng = bench_util::Rng(17);
    for form in [
        "parse_hyphenated",
        "parse_upper",
        "parse_simple",
        "parse_braced",
        "parse_urn",
        "parse_invalid",
    ] {
        let inputs = texts(&mut rng, form);
        let ns = ns_per_op(COUNT, || {
            inputs.iter().filter(|text| parse(black_box(text)).is_some()).count()
        });
        let accepted = inputs.iter().filter(|text| parse(text).is_some()).count();
        assert_eq!(accepted, if form == "parse_invalid" { 0 } else { COUNT }, "{form}");
        emit(form, ns, COUNT);
    }

    let ids: Vec<Id> = texts(&mut rng, "parse_hyphenated")
        .iter()
        .map(|text| parse(text).unwrap())
        .collect();
    let mut buf = String::with_capacity(64);
    let ns = ns_per_op(COUNT, || {
        ids.iter()
            .map(|id| {
                buf.clear();
                write_hyphenated(id, &mut buf);
                buf.len()
            })
            .sum()
    });
    emit("format_hyphenated_reused", ns, COUNT);
    let ns = ns_per_op(COUNT, || {
        ids.iter()
            .map(|id| {
                let mut s = String::new();
                write_hyphenated(id, &mut s);
                s.len()
            })
            .sum()
    });
    emit("format_hyphenated_new_string", ns, COUNT);
    let ns = ns_per_op(COUNT, || {
        ids.iter()
            .map(|id| {
                buf.clear();
                write_simple(id, &mut buf);
                buf.len()
            })
            .sum()
    });
    emit("format_simple_reused", ns, COUNT);
    let round_trip = ids.iter().all(|id| {
        buf.clear();
        write_hyphenated(id, &mut buf);
        parse(&buf).as_ref() == Some(id)
    });
    record!("impl" => impl_name, "case" => "summary", "round_trip_ok" => u64::from(round_trip), "peak_rss_bytes" => peak_rss_bytes(),
        "load_start" => load, "load_end" => load_average());
}
