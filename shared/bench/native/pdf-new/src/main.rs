//! `pdf-new <list file> <passes>`: opens every PDF in the list with fileid-pdf and extracts all text.

use bench_util::{cpu_seconds, load_average, peak_rss_bytes, quantile, record};
use fileid_pdf::Document;
use std::time::Instant;

const TEXT_LIMIT: usize = 8 << 20;

fn main() {
    let args = bench_util::args();
    let files: Vec<String> = std::fs::read_to_string(&args[0]).unwrap().lines().filter(|l| !l.is_empty()).map(String::from).collect();
    let passes: usize = args[1].parse().unwrap();
    let load = load_average();
    let (mut totals, mut per_file_ms) = (Vec::new(), Vec::new());
    let (mut opened, mut text_bytes, mut pages) = (0, 0, 0);
    let cpu = cpu_seconds();
    for pass in 0..passes {
        let started = Instant::now();
        let (mut ok, mut bytes_out, mut page_total) = (0, 0, 0);
        for path in &files {
            let one = Instant::now();
            let Ok(bytes) = std::fs::read(path) else { continue };
            if let Ok(doc) = Document::open(bytes) {
                if let Ok(count) = doc.page_count() {
                    page_total += count;
                }
                if let Ok(text) = doc.text(TEXT_LIMIT) {
                    bytes_out += text.len();
                    ok += 1;
                }
            }
            if pass == passes - 1 {
                per_file_ms.push(one.elapsed().as_secs_f64() * 1e3);
            }
        }
        totals.push(started.elapsed().as_secs_f64());
        (opened, text_bytes, pages) = (ok, bytes_out, page_total);
    }
    record!("impl" => "fileid-pdf", "files" => files.len(), "text_ok" => opened, "text_bytes" => text_bytes, "pages" => pages,
        "total_s_median" => quantile(&totals, 0.5), "total_s_min" => quantile(&totals, 0.0), "runs" => totals.len(),
        "per_file_ms_median" => quantile(&per_file_ms, 0.5), "per_file_ms_p95" => quantile(&per_file_ms, 0.95),
        "cpu_s_per_pass" => (cpu_seconds() - cpu) / passes as f64, "peak_rss_bytes" => peak_rss_bytes(), "load_start" => load, "load_end" => load_average());
}
