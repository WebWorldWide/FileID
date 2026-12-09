// Shared by every EXIF benchmark binary. Each defines two adapters over the reader under test:
// `engine_read(bytes) -> Option<Fields>` (strict read, then the tags the engine's decode.rs asks for) and
// `dump(bytes, out) -> bool` (every field rendered as "ifd/context/tag=value" lines; false on a refused file).
//
// usage: <bin> run <list> <passes> [head_small head_deep chunk_mb]
//        <bin> rss <list> [head_small head_deep]
//        <bin> dump <list> <output> [head_small head_deep]
// <list> holds one path per line. A file's head is read as the engine's capture_time_from_head does: 256 KiB, or 4 MiB
// for HEIF/AVIF, TIFF and RAW extensions. `run` loads heads in chunks of chunk_mb (untimed), makes one untimed warm
// pass, then times <passes> passes over each chunk; per-file time is a pass's total over the files it read.

use bench_util::{CountingAlloc, load_average, peak_rss_bytes, quantile, record};
use std::collections::BTreeMap;
use std::hint::black_box;
use std::io::{Read, Write};
use std::time::Instant;

use crate::{dump, engine_read};

#[derive(Debug, Default, PartialEq)]
pub struct Fields {
    pub model: Option<String>,
    pub latitude: Option<(String, Vec<f64>)>,
    pub longitude: Option<(String, Vec<f64>)>,
    pub date_original: Option<String>,
    pub offset_original: Option<String>,
    pub subsec_original: Option<String>,
    pub date_digitized: Option<String>,
    pub orientation: Option<u32>,
    pub color_space: Option<u32>,
}

impl Fields {
    fn weight(&self) -> usize {
        self.model.as_ref().map_or(0, String::len)
            + self.date_original.as_ref().map_or(0, String::len)
            + self.latitude.as_ref().map_or(0, |(_, v)| v.len())
            + self.orientation.unwrap_or(0) as usize
            + self.color_space.unwrap_or(0) as usize
    }
}

const DEEP: &[&str] = &[
    "heic", "heif", "avif", "tif", "tiff", "arw", "cr2", "cr3", "nef", "nrw", "orf", "rw2", "raf", "dng", "pef", "srw",
];

pub fn format_of(path: &str) -> String {
    let ext = path.rsplit_once('.').map_or("", |(_, e)| e).to_ascii_lowercase();
    match ext.as_str() {
        "jpeg" | "jpe" => "jpg".into(),
        "tif" => "tiff".into(),
        "heif" => "heic".into(),
        _ => ext,
    }
}

fn head_bytes(path: &str, small: u64, deep: u64) -> u64 {
    if DEEP.contains(&format_of(path).as_str()) {
        deep
    } else {
        small
    }
}

fn read_head(path: &str, limit: u64) -> Vec<u8> {
    let mut out = Vec::new();
    if let Ok(file) = std::fs::File::open(path) {
        let _ = file.take(limit).read_to_end(&mut out);
    }
    out
}

fn list(path: &str) -> Vec<String> {
    std::fs::read_to_string(path)
        .unwrap()
        .lines()
        .filter(|l| !l.is_empty())
        .map(str::to_owned)
        .collect()
}

#[derive(Default)]
struct Totals {
    files: usize,
    ok: usize,
    bytes: u64,
    pass_seconds: Vec<f64>,
    dump_seconds: Vec<f64>,
    heap_peak_max: usize,
    heap_peak_sum: u64,
}

fn arg(args: &[String], index: usize, default: u64) -> u64 {
    args.get(index).map_or(default, |a| a.parse().unwrap())
}

pub fn main(impl_name: &str) {
    let args = bench_util::args();
    let load = load_average();
    match args[0].as_str() {
        "run" => {
            let paths = list(&args[1]);
            let passes: usize = args[2].parse().unwrap();
            let (small, deep) = (arg(&args, 3, 256 << 10), arg(&args, 4, 4 << 20));
            let chunk_bytes = arg(&args, 5, 512) << 20;
            let mut totals: BTreeMap<String, Totals> = BTreeMap::new();
            let mut start = 0;
            let wall = Instant::now();
            while start < paths.len() {
                let mut chunk: Vec<(String, Vec<u8>)> = Vec::new();
                let mut held = 0u64;
                while start < paths.len() && held < chunk_bytes {
                    let path = &paths[start];
                    let head = read_head(path, head_bytes(path, small, deep));
                    held += head.len() as u64;
                    chunk.push((format_of(path), head));
                    start += 1;
                }
                let mut by_format: BTreeMap<&str, Vec<&[u8]>> = BTreeMap::new();
                for (format, head) in &chunk {
                    by_format.entry(format).or_default().push(head);
                }
                for (format, heads) in by_format {
                    let entry = totals.entry(format.to_owned()).or_default();
                    entry.files += heads.len();
                    entry.bytes += heads.iter().map(|h| h.len() as u64).sum::<u64>();
                    for head in &heads {
                        CountingAlloc::enable();
                        let fields = engine_read(head);
                        let peak = CountingAlloc::peak();
                        CountingAlloc::disable();
                        entry.ok += usize::from(fields.is_some());
                        entry.heap_peak_max = entry.heap_peak_max.max(peak);
                        entry.heap_peak_sum += peak as u64;
                    }
                    entry.pass_seconds.resize(passes, 0.0);
                    for slot in entry.pass_seconds.iter_mut() {
                        let begin = Instant::now();
                        let weight: usize = heads
                            .iter()
                            .map(|h| engine_read(black_box(h)).map_or(0, |f| f.weight()))
                            .sum();
                        *slot += begin.elapsed().as_secs_f64();
                        black_box(weight);
                    }
                    entry.dump_seconds.resize(passes, 0.0);
                    let mut text = String::with_capacity(1 << 16);
                    for slot in entry.dump_seconds.iter_mut() {
                        let begin = Instant::now();
                        let lines: usize = heads
                            .iter()
                            .map(|h| {
                                text.clear();
                                dump(black_box(h), &mut text);
                                text.len()
                            })
                            .sum();
                        *slot += begin.elapsed().as_secs_f64();
                        black_box(lines);
                    }
                }
            }
            let wall_seconds = wall.elapsed().as_secs_f64();
            let (mut files, mut ok, mut bytes) = (0, 0, 0u64);
            let mut all = vec![0.0; passes];
            let mut all_dump = vec![0.0; passes];
            let mut heap_max = 0;
            for (format, t) in &totals {
                let median = quantile(&t.pass_seconds, 0.5);
                record!("impl" => impl_name, "case" => "engine_read", "format" => format.as_str(), "files" => t.files,
                    "ok" => t.ok, "head_bytes" => t.bytes, "ns_per_file" => median * 1e9 / t.files as f64,
                    "files_per_s" => t.files as f64 / median,
                    "dump_ns_per_file" => quantile(&t.dump_seconds, 0.5) * 1e9 / t.files as f64,
                    "heap_peak_max" => t.heap_peak_max,
                    "heap_peak_mean" => t.heap_peak_sum as f64 / t.files as f64, "passes" => passes, "load_start" => load,
                    "load_end" => load_average());
                files += t.files;
                ok += t.ok;
                bytes += t.bytes;
                heap_max = heap_max.max(t.heap_peak_max);
                for (sum, s) in all.iter_mut().zip(&t.pass_seconds) {
                    *sum += s;
                }
                for (sum, s) in all_dump.iter_mut().zip(&t.dump_seconds) {
                    *sum += s;
                }
            }
            let median = quantile(&all, 0.5);
            record!("impl" => impl_name, "case" => "engine_read", "format" => "all", "files" => files, "ok" => ok,
                "head_bytes" => bytes, "ns_per_file" => median * 1e9 / files as f64, "files_per_s" => files as f64 / median,
                "dump_ns_per_file" => quantile(&all_dump, 0.5) * 1e9 / files as f64,
                "heap_peak_max" => heap_max, "passes" => passes, "wall_seconds" => wall_seconds,
                "peak_rss_bytes" => peak_rss_bytes(), "load_start" => load, "load_end" => load_average());
        }
        "rss" => {
            let paths = list(&args[1]);
            let (small, deep) = (arg(&args, 2, 256 << 10), arg(&args, 3, 4 << 20));
            let before = peak_rss_bytes();
            let begin = Instant::now();
            let mut ok = 0;
            for path in &paths {
                let head = read_head(path, head_bytes(path, small, deep));
                ok += usize::from(engine_read(&head).is_some());
            }
            record!("impl" => impl_name, "case" => "stream_rss", "files" => paths.len(), "ok" => ok,
                "seconds" => begin.elapsed().as_secs_f64(), "peak_rss_before" => before, "peak_rss_bytes" => peak_rss_bytes(),
                "load_start" => load, "load_end" => load_average());
        }
        "dump" => {
            let paths = list(&args[1]);
            let mut out = std::io::BufWriter::new(std::fs::File::create(&args[2]).unwrap());
            let (small, deep) = (arg(&args, 3, 256 << 10), arg(&args, 4, 4 << 20));
            let mut text = String::new();
            for path in &paths {
                let head = read_head(path, head_bytes(path, small, deep));
                text.clear();
                let accepted = dump(&head, &mut text);
                writeln!(
                    out,
                    "=== {path}\t{}\t{:?}",
                    if accepted { "ok" } else { "refused" },
                    engine_read(&head)
                )
                .unwrap();
                out.write_all(text.as_bytes()).unwrap();
            }
        }
        other => panic!("unknown mode {other}"),
    }
}
