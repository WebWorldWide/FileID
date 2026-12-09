// Shared by every audio-tag benchmark binary. Each defines two adapters over the reader under test, both returning
// (field, value) pairs in the reader's order with field one of "title", "artist", "album_artist", "album":
// `read_file(path)` opens the file and reads through it, and `read_slice(path, bytes)` reads a file held in memory
// (the path is there for readers that take an extension hint).
//
// usage: <bin> file <list> <passes>
//        <bin> slice <list> <passes> [max_mb chunk_mb]
//        <bin> engine-rss <list>
//        <bin> dump <list> <output>  (a "=== path<TAB>count" line, then "field<TAB>{value:?}" per tag)
// `file` makes one untimed warm pass, then times <passes> passes per format, so per-file time includes open and reads
// served from the page cache. `slice` loads files of at most max_mb (16, the engine's FULL_HASH_MAX_BYTES) in chunks
// of chunk_mb, untimed, then times passes over each chunk. `engine-rss` reads each file the way the engine does
// (whole file into memory up to 16 MiB, else through the file) and reports peak RSS.

use bench_util::{CountingAlloc, load_average, peak_rss_bytes, quantile, record};
use std::collections::BTreeMap;
use std::hint::black_box;
use std::io::Write;
use std::time::Instant;

use crate::{read_file, read_slice};

pub type Tags = Vec<(&'static str, String)>;

const ENGINE_SLICE_MAX: u64 = 16 << 20;

fn format_of(path: &str) -> String {
    path.rsplit_once('.').map_or("", |(_, e)| e).to_ascii_lowercase()
}

fn list(path: &str) -> Vec<String> {
    std::fs::read_to_string(path)
        .unwrap()
        .lines()
        .filter(|l| !l.is_empty())
        .map(str::to_owned)
        .collect()
}

fn grouped(paths: &[String]) -> BTreeMap<String, Vec<String>> {
    let mut groups: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for path in paths {
        groups.entry(format_of(path)).or_default().push(path.clone());
    }
    groups
}

fn weight(tags: &Tags) -> usize {
    tags.iter().map(|(_, v)| v.len()).sum()
}

fn emit_totals(
    impl_name: &str,
    case: &str,
    load: f64,
    totals: &BTreeMap<String, (usize, usize, u64, Vec<f64>, usize)>,
) {
    let passes = totals.values().next().map_or(0, |t| t.3.len());
    let mut all = vec![0.0; passes];
    let (mut files, mut tagged, mut bytes, mut heap) = (0, 0, 0, 0);
    for (format, (count, with_tags, size, seconds, heap_max)) in totals {
        let median = quantile(seconds, 0.5);
        record!("impl" => impl_name, "case" => case, "format" => format.as_str(), "files" => *count,
            "files_with_tags" => *with_tags, "bytes" => *size, "us_per_file" => median * 1e6 / *count as f64,
            "files_per_s" => *count as f64 / median, "heap_peak_max" => *heap_max, "passes" => passes,
            "load_start" => load, "load_end" => load_average());
        files += count;
        tagged += with_tags;
        bytes += size;
        heap = heap.max(*heap_max);
        for (sum, s) in all.iter_mut().zip(seconds) {
            *sum += s;
        }
    }
    let median = quantile(&all, 0.5);
    record!("impl" => impl_name, "case" => case, "format" => "all", "files" => files, "files_with_tags" => tagged,
        "bytes" => bytes, "us_per_file" => median * 1e6 / files as f64, "files_per_s" => files as f64 / median,
        "heap_peak_max" => heap, "passes" => passes, "peak_rss_bytes" => peak_rss_bytes(), "load_start" => load,
        "load_end" => load_average());
}

pub fn main(impl_name: &str) {
    let args = bench_util::args();
    let load = load_average();
    match args[0].as_str() {
        "file" => {
            let passes: usize = args[2].parse().unwrap();
            let mut totals = BTreeMap::new();
            for (format, paths) in grouped(&list(&args[1])) {
                let size: u64 = paths.iter().map(|p| std::fs::metadata(p).map_or(0, |m| m.len())).sum();
                let mut with_tags = 0;
                let mut heap_max = 0;
                for path in &paths {
                    CountingAlloc::enable();
                    let tags = read_file(path);
                    heap_max = heap_max.max(CountingAlloc::peak());
                    CountingAlloc::disable();
                    with_tags += usize::from(!tags.is_empty());
                }
                let seconds: Vec<f64> = (0..passes)
                    .map(|_| {
                        let begin = Instant::now();
                        black_box(paths.iter().map(|p| weight(&read_file(black_box(p)))).sum::<usize>());
                        begin.elapsed().as_secs_f64()
                    })
                    .collect();
                totals.insert(format, (paths.len(), with_tags, size, seconds, heap_max));
            }
            emit_totals(impl_name, "file", load, &totals);
        }
        "slice" => {
            let passes: usize = args[2].parse().unwrap();
            let max = args.get(3).map_or(16, |a| a.parse().unwrap()) << 20;
            let chunk_bytes: u64 = args.get(4).map_or(512, |a| a.parse().unwrap()) << 20;
            let mut totals: BTreeMap<String, (usize, usize, u64, Vec<f64>, usize)> = BTreeMap::new();
            for (format, paths) in grouped(&list(&args[1])) {
                let paths: Vec<&String> = paths
                    .iter()
                    .filter(|p| std::fs::metadata(p).is_ok_and(|m| m.len() <= max))
                    .collect();
                if paths.is_empty() {
                    continue;
                }
                let entry = totals.entry(format).or_insert_with(|| (0, 0, 0, vec![0.0; passes], 0));
                for chunk_paths in chunked(&paths, chunk_bytes) {
                    let chunk: Vec<(&String, Vec<u8>)> = chunk_paths
                        .iter()
                        .map(|p| (*p, std::fs::read(p).unwrap_or_default()))
                        .collect();
                    for (path, bytes) in &chunk {
                        CountingAlloc::enable();
                        let tags = read_slice(path, bytes);
                        entry.4 = entry.4.max(CountingAlloc::peak());
                        CountingAlloc::disable();
                        entry.0 += 1;
                        entry.1 += usize::from(!tags.is_empty());
                        entry.2 += bytes.len() as u64;
                    }
                    for slot in entry.3.iter_mut() {
                        let begin = Instant::now();
                        black_box(
                            chunk
                                .iter()
                                .map(|(p, b)| weight(&read_slice(p, black_box(b))))
                                .sum::<usize>(),
                        );
                        *slot += begin.elapsed().as_secs_f64();
                    }
                }
            }
            emit_totals(impl_name, "slice", load, &totals);
        }
        "engine-rss" => {
            let paths = list(&args[1]);
            let before = peak_rss_bytes();
            let begin = Instant::now();
            let mut tagged = 0;
            for path in &paths {
                let small = std::fs::metadata(path).is_ok_and(|m| m.len() <= ENGINE_SLICE_MAX);
                let tags = if small {
                    read_slice(path, &std::fs::read(path).unwrap_or_default())
                } else {
                    read_file(path)
                };
                tagged += usize::from(!tags.is_empty());
            }
            record!("impl" => impl_name, "case" => "engine_rss", "files" => paths.len(), "files_with_tags" => tagged,
                "seconds" => begin.elapsed().as_secs_f64(), "peak_rss_before" => before,
                "peak_rss_bytes" => peak_rss_bytes(), "load_start" => load, "load_end" => load_average());
        }
        "dump" => {
            let mut out = std::io::BufWriter::new(std::fs::File::create(&args[2]).unwrap());
            for path in list(&args[1]) {
                let tags = read_file(&path);
                writeln!(out, "=== {path}\t{}", tags.len()).unwrap();
                for (field, value) in tags {
                    writeln!(out, "{field}\t{value:?}").unwrap();
                }
            }
        }
        other => panic!("unknown mode {other}"),
    }
}

fn chunked<'a>(paths: &'a [&'a String], limit: u64) -> Vec<&'a [&'a String]> {
    let mut chunks = Vec::new();
    let (mut start, mut held) = (0, 0u64);
    for (i, path) in paths.iter().enumerate() {
        held += std::fs::metadata(path).map_or(0, |m| m.len());
        if held >= limit {
            chunks.push(&paths[start..=i]);
            start = i + 1;
            held = 0;
        }
    }
    if start < paths.len() {
        chunks.push(&paths[start..]);
    }
    chunks
}
