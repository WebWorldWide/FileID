//! Per-file mutation pass from the design note: every generated seed, and every synthetic and producer-made
//! corpus PDF when `FILEID_PDF_CORPUS` is set, gets a fixed number of mutants. No mutant may panic or run past
//! the time bound. `FILEID_PDF_FILE_SEED` sets the base seed; each file adds its position in the list, and
//! failure messages name that per-file seed.

mod common;

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use common::{Rng, exercise, mutate};
use fileid_pdf::testkit::{PdfBuilder, text_pdf, zlib_stored};

const MAX_TIME: Duration = Duration::from_secs(2);
const DEFAULT_MUTANTS_PER_FILE: usize = 200;
const DEFAULT_SEED: u64 = 0xC0FF_EE00_0000_0001;

fn env_or<T: std::str::FromStr>(name: &str, default: T) -> T {
    std::env::var(name)
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(default)
}

fn generated_seeds() -> Vec<(String, Vec<u8>)> {
    let mut b = PdfBuilder::default();
    let catalog = b.reserve();
    let tree = b.reserve();
    let font =
        b.add("<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>");
    let content = b.add_stream(
        "/Filter /FlateDecode",
        &zlib_stored(b"BT /F1 9 Tf 10 10 Td (flate) Tj ET"),
    );
    let page = b.add(format!(
        "<< /Type /Page /Parent {tree} 0 R /MediaBox [0 0 200 200] /Rotate 90 /Resources << /Font << /F1 {font} 0 R >> >> /Contents {content} 0 R >>"
    ));
    b.set(
        tree,
        format!("<< /Type /Pages /Kids [{page} 0 R] /Count 1 >>"),
    );
    b.set(catalog, format!("<< /Type /Catalog /Pages {tree} 0 R >>"));
    let all: Vec<u32> = (1..=b.object_count() as u32).collect();
    vec![
        (
            "text_pdf".to_string(),
            text_pdf(&["Hello world", "Second page"]),
        ),
        ("classic".to_string(), b.classic(catalog)),
        (
            "object_stream".to_string(),
            b.with_object_stream(catalog, &all),
        ),
        ("xref_stream".to_string(), b.with_xref_stream(catalog)),
    ]
}

/// Synthetic and producer-made PDFs from `tools/make_corpus.py`, in a stable order.
fn corpus_files(root: &str) -> Vec<(String, Vec<u8>)> {
    let mut paths: Vec<PathBuf> = ["synthetic", "producer"]
        .iter()
        .filter_map(|dir| std::fs::read_dir(Path::new(root).join(dir)).ok())
        .flatten()
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.extension().is_some_and(|e| e == "pdf"))
        .collect();
    paths.sort();
    paths
        .into_iter()
        .filter_map(|path| {
            let bytes = std::fs::read(&path).ok()?;
            Some((path.display().to_string(), bytes))
        })
        .collect()
}

/// Runs `count` mutants of `base`, returning one label per mutant that panicked or ran too long.
fn run_file(name: &str, base: &[u8], count: usize, seed: u64) -> Vec<String> {
    let mut rng = Rng(seed);
    let mut failures = Vec::new();
    for index in 0..count {
        let mutant = mutate(&mut rng, base);
        let started = Instant::now();
        let outcome = catch_unwind(AssertUnwindSafe(|| exercise(mutant)));
        let elapsed = started.elapsed();
        if outcome.is_err() {
            failures.push(format!("{name} mutant {index} (seed {seed}): panicked"));
        } else if elapsed > MAX_TIME {
            failures.push(format!(
                "{name} mutant {index} (seed {seed}): took {elapsed:?}"
            ));
        }
    }
    failures
}

#[test]
fn every_file_survives_its_mutants() {
    let count = env_or("FILEID_PDF_PER_FILE_MUTANTS", DEFAULT_MUTANTS_PER_FILE);
    let seed = env_or("FILEID_PDF_FILE_SEED", DEFAULT_SEED);
    let mut inputs = generated_seeds();
    if let Ok(root) = std::env::var("FILEID_PDF_CORPUS") {
        inputs.extend(corpus_files(&root));
    }
    let quiet = std::panic::take_hook();
    std::panic::set_hook(Box::new(|_| {}));
    let failures: Vec<String> = inputs
        .iter()
        .enumerate()
        .flat_map(|(i, (name, bytes))| run_file(name, bytes, count, seed.wrapping_add(i as u64)))
        .collect();
    std::panic::set_hook(quiet);
    assert!(
        failures.is_empty(),
        "{} failing mutants:\n{}",
        failures.len(),
        failures
            .iter()
            .take(20)
            .cloned()
            .collect::<Vec<_>>()
            .join("\n")
    );
}
