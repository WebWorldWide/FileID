//! `pdf-old <list file> <passes> <libpdfium dir>`: opens every PDF with pdfium-render and extracts all text, binding
//! the library once.

use bench_util::{cpu_seconds, load_average, peak_rss_bytes, quantile, record};
use pdfium_render::prelude::*;
use std::time::Instant;

fn main() {
    let args = bench_util::args();
    let files: Vec<String> = std::fs::read_to_string(&args[0]).unwrap().lines().filter(|l| !l.is_empty()).map(String::from).collect();
    let passes: usize = args[1].parse().unwrap();
    let bindings = Pdfium::bind_to_library(Pdfium::pdfium_platform_library_name_at_path(&args[2])).expect("bind libpdfium");
    let pdfium = Pdfium::new(bindings);
    let load = load_average();
    let (mut totals, mut per_file_ms) = (Vec::new(), Vec::new());
    let (mut opened, mut text_bytes, mut pages) = (0, 0, 0);
    let cpu = cpu_seconds();
    for pass in 0..passes {
        let started = Instant::now();
        let (mut ok, mut bytes_out, mut page_total) = (0, 0, 0);
        for path in &files {
            let one = Instant::now();
            if let Ok(doc) = pdfium.load_pdf_from_file(path, None) {
                let mut text = String::new();
                page_total += doc.pages().len() as usize;
                for page in doc.pages().iter() {
                    let Ok(page_text) = page.text() else { continue };
                    let all = page_text.all();
                    if !text.is_empty() && !all.is_empty() {
                        text.push('\n');
                    }
                    text.push_str(&all);
                }
                bytes_out += text.len();
                ok += 1;
            }
            if pass == passes - 1 {
                per_file_ms.push(one.elapsed().as_secs_f64() * 1e3);
            }
        }
        totals.push(started.elapsed().as_secs_f64());
        (opened, text_bytes, pages) = (ok, bytes_out, page_total);
    }
    record!("impl" => "pdfium-render", "files" => files.len(), "text_ok" => opened, "text_bytes" => text_bytes, "pages" => pages,
        "total_s_median" => quantile(&totals, 0.5), "total_s_min" => quantile(&totals, 0.0), "runs" => totals.len(),
        "per_file_ms_median" => quantile(&per_file_ms, 0.5), "per_file_ms_p95" => quantile(&per_file_ms, 0.95),
        "cpu_s_per_pass" => (cpu_seconds() - cpu) / passes as f64, "peak_rss_bytes" => peak_rss_bytes(), "load_start" => load, "load_end" => load_average());
}
