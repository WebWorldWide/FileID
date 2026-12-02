//! Turns per-file results into the gate summary.

use std::collections::BTreeMap;

use crate::cer;
use crate::{FileResult, Outcome};

const MIN_ORACLE_CHARS: usize = 20;
const MAX_UNMAPPED_SHARE: f64 = 0.05;

struct Judgement {
    handled: bool,
    bucket: Option<String>,
    cer_truth: Option<f64>,
    cer_oracle: Option<f64>,
    oracle_vs_truth: Option<f64>,
}

fn judge(r: &FileResult) -> Judgement {
    let ours = cer::collapse_whitespace(&r.our_text);
    let expectation = r.truth.as_deref().map(str::trim);
    let oracle = r.oracle_text.as_deref().map(cer::collapse_whitespace);
    let mut j = Judgement {
        handled: false,
        bucket: None,
        cer_truth: None,
        cer_oracle: None,
        oracle_vs_truth: None,
    };
    match (&r.outcome, expectation) {
        (Outcome::Failed(why), Some("#ENCRYPTED")) if why == "encrypted" => j.handled = true,
        (Outcome::Failed(why), _) => j.bucket = Some(why.clone()),
        (Outcome::Opened, Some("#ENCRYPTED")) => j.bucket = Some("encrypted file opened".into()),
        (Outcome::Opened, Some("#NOTEXT")) => {
            j.handled = ours.is_empty();
            if !j.handled {
                j.bucket = Some("text invented for an image-only page".into());
            }
        }
        (Outcome::Opened, truth) => {
            if let Some(truth) = truth {
                j.cer_truth = Some(cer::rate(&cer::collapse_whitespace(truth), &ours));
            }
            if let (Some(oracle), Some(truth)) = (&oracle, truth) {
                j.oracle_vs_truth = Some(cer::rate(&cer::collapse_whitespace(truth), oracle));
            }
            if let Some(oracle) = &oracle {
                j.cer_oracle = Some(cer::rate(oracle, &ours));
            }
            let oracle_chars = oracle
                .as_deref()
                .map_or(0, |o| o.chars().filter(|c| !c.is_whitespace()).count());
            let our_chars = ours.chars().filter(|c| !c.is_whitespace()).count();
            let unmapped_share = if r.glyphs == 0 {
                0.0
            } else {
                r.unmapped as f64 / r.glyphs as f64
            };
            j.bucket = if r.pages_failed > 0 {
                Some("page content failed".into())
            } else if oracle_chars >= MIN_ORACLE_CHARS && our_chars * 2 < oracle_chars {
                Some(
                    if unmapped_share > MAX_UNMAPPED_SHARE {
                        "no unicode map for fonts"
                    } else {
                        "text missing"
                    }
                    .into(),
                )
            } else if unmapped_share > MAX_UNMAPPED_SHARE {
                Some("many unmapped glyphs".into())
            } else {
                None
            };
            j.handled = j.bucket.is_none();
        }
    }
    j
}

fn stats(values: &mut [f64]) -> (f64, f64, f64) {
    values.sort_by(f64::total_cmp);
    (
        cer::percentile(values, 0.5),
        cer::percentile(values, 0.95),
        values.iter().copied().fold(0.0, f64::max),
    )
}

pub fn print(label: &str, results: &[FileResult], verbose: bool) {
    println!("== {label}: {} files", results.len());
    let mut buckets: BTreeMap<String, usize> = BTreeMap::new();
    let (mut handled, mut page_match, mut page_known) = (0usize, 0usize, 0usize);
    let (mut cer_truth, mut cer_oracle, mut cer_ws) = (Vec::new(), Vec::new(), Vec::new());
    let mut cer_ws_all = Vec::new();
    let (mut ours, mut theirs) = (0.0, 0.0);
    let mut memory_over = Vec::new();
    let (mut oracle_truth, mut flagged_oracle_also_wrong, mut flagged) =
        (Vec::new(), 0usize, 0usize);
    for r in results {
        let j = judge(r);
        handled += usize::from(j.handled);
        if let Some(b) = &j.bucket {
            *buckets.entry(b.clone()).or_default() += 1;
        }
        if let (Some(a), Some(b)) = (r.our_pages, r.oracle_pages) {
            page_known += 1;
            page_match += usize::from(a == b);
        }
        oracle_truth.extend(j.oracle_vs_truth);
        if j.bucket.is_some() && j.cer_truth.is_some() {
            flagged += 1;
            flagged_oracle_also_wrong += usize::from(j.oracle_vs_truth.is_some_and(|c| c >= 0.5));
        }
        cer_truth.extend(j.cer_truth);
        cer_oracle.extend(j.cer_oracle);
        if let (Some(o), Outcome::Opened) = (&r.oracle_text, &r.outcome) {
            cer_ws_all.push(cer::rate(
                &cer::strip_whitespace(o),
                &cer::strip_whitespace(&r.our_text),
            ));
        }
        if let (Some(o), true) = (&r.oracle_text, j.handled) {
            cer_ws.push(cer::rate(
                &cer::strip_whitespace(o),
                &cer::strip_whitespace(&r.our_text),
            ));
        }
        ours += r.our_time.as_secs_f64();
        theirs += r.oracle_time.as_secs_f64();
        if let Some(rss) = r.peak_rss {
            let allowed = 3 * r.bytes as u64 + (16 << 20);
            memory_over.push((rss, allowed, r.name.clone()));
        }
        if verbose {
            println!(
                "  {:<52} {:>8}B pages {:?}/{:?} cer_truth {:?} cer_oracle {:?} {:?}",
                r.name,
                r.bytes,
                r.our_pages,
                r.oracle_pages,
                j.cer_truth.map(|v| (v * 1000.0).round() / 10.0),
                j.cer_oracle.map(|v| (v * 1000.0).round() / 10.0),
                j.bucket
            );
        }
    }
    let pct = |n: usize, d: usize| {
        if d == 0 {
            0.0
        } else {
            100.0 * n as f64 / d as f64
        }
    };
    println!(
        "handled: {handled}/{} ({:.1}%)",
        results.len(),
        pct(handled, results.len())
    );
    println!(
        "page count equals poppler: {page_match}/{page_known} ({:.1}%)",
        pct(page_match, page_known)
    );
    if !cer_truth.is_empty() {
        let (median, p95, worst) = stats(&mut cer_truth);
        println!(
            "CER vs ground truth (whitespace collapsed): median {:.2}% p95 {:.2}% worst {:.2}% over {} files",
            median * 100.0,
            p95 * 100.0,
            worst * 100.0,
            cer_truth.len()
        );
    }
    if !oracle_truth.is_empty() {
        let (median, p95, worst) = stats(&mut oracle_truth);
        println!(
            "pdftotext CER vs ground truth: median {:.2}% p95 {:.2}% worst {:.2}% over {} files; of {flagged} files we flag, pdftotext is also at least 50% wrong on {flagged_oracle_also_wrong}",
            median * 100.0,
            p95 * 100.0,
            worst * 100.0,
            oracle_truth.len()
        );
    }
    if !cer_oracle.is_empty() {
        let (median, p95, worst) = stats(&mut cer_oracle);
        println!(
            "CER vs pdftotext (whitespace collapsed): median {:.2}% p95 {:.2}% worst {:.2}% over {} files",
            median * 100.0,
            p95 * 100.0,
            worst * 100.0,
            cer_oracle.len()
        );
    }
    if !cer_ws.is_empty() {
        let (median, p95, _) = stats(&mut cer_ws);
        println!(
            "CER vs pdftotext (whitespace ignored, handled files): median {:.2}% p95 {:.2}%",
            median * 100.0,
            p95 * 100.0
        );
    }
    if !cer_ws_all.is_empty() {
        let (median, p95, worst) = stats(&mut cer_ws_all);
        println!(
            "CER vs pdftotext (whitespace ignored, every opened file): median {:.2}% p95 {:.2}% worst {:.2}% over {} files",
            median * 100.0,
            p95 * 100.0,
            worst * 100.0,
            cer_ws_all.len()
        );
    }
    println!(
        "time: ours {:.3}s total, pdftotext {:.3}s total including process start (ratio {:.2})",
        ours,
        theirs,
        if theirs > 0.0 { ours / theirs } else { 0.0 }
    );
    if !memory_over.is_empty() {
        let within = memory_over
            .iter()
            .filter(|(rss, allowed, _)| rss <= allowed)
            .count();
        let worst = memory_over
            .iter()
            .max_by_key(|(rss, allowed, _)| rss * 1000 / allowed.max(&1))
            .map(|(rss, _, n)| (rss >> 20, n.clone()));
        println!(
            "peak memory within 3x file size + 16 MB: {within}/{} worst {:?} MB",
            memory_over.len(),
            worst
        );
    }
    print_image_gate(results);
    for (bucket, n) in &buckets {
        println!("  not handled: {bucket}: {n}");
    }
}

fn print_image_gate(results: &[FileResult]) {
    let with_images: Vec<&FileResult> = results
        .iter()
        .filter(|r| !r.oracle_images.is_empty())
        .collect();
    if with_images.is_empty() {
        return;
    }
    let (mut found, mut same_size) = (0usize, 0usize);
    let mut failures: BTreeMap<String, usize> = BTreeMap::new();
    for r in &with_images {
        match &r.our_image {
            Some(Ok(size)) => {
                found += 1;
                same_size += usize::from(r.oracle_images.contains(size));
            }
            Some(Err(why)) => *failures.entry(why.clone()).or_default() += 1,
            None => *failures.entry("image not found".into()).or_default() += 1,
        }
    }
    println!(
        "page-1 image: poppler lists one on {} files; ours decodes {found}, dimensions in poppler's list {same_size}",
        with_images.len()
    );
    for (why, n) in failures {
        println!("  page image missing: {why}: {n}");
    }
}
