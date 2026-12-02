//! Measurement harness for fileid-pdf: runs the reader over a corpus and compares it with poppler.
#![forbid(unsafe_code)]

mod cer;
mod oracle;
mod report;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use fileid_pdf::{Document, PdfError};

const TEXT_LIMIT: usize = 8 << 20;

#[derive(Debug, Default, Clone)]
pub struct FileResult {
    pub name: String,
    pub bytes: usize,
    pub outcome: Outcome,
    pub our_pages: Option<usize>,
    pub our_image: Option<Result<(usize, usize), String>>,
    pub oracle_images: Vec<(usize, usize)>,
    pub oracle_pages: Option<usize>,
    pub our_text: String,
    pub oracle_text: Option<String>,
    pub truth: Option<String>,
    pub pages_failed: usize,
    pub glyphs: usize,
    pub unmapped: usize,
    pub our_time: Duration,
    pub oracle_time: Duration,
    pub peak_rss: Option<u64>,
}

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub enum Outcome {
    #[default]
    Opened,
    Failed(String),
}

fn analyse(path: &Path) -> FileResult {
    let bytes = std::fs::read(path).unwrap_or_default();
    let mut result = FileResult {
        name: path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default(),
        bytes: bytes.len(),
        ..FileResult::default()
    };
    let started = Instant::now();
    match Document::open(bytes) {
        Ok(doc) => {
            result.our_pages = doc.page_count().ok();
            result.our_image = match doc.page_image(0) {
                Ok(Some(img)) => Some(Ok((img.width, img.height))),
                Ok(None) => None,
                Err(e) => Some(Err(bucket(&e))),
            };
            match doc.text_report(TEXT_LIMIT) {
                Ok(r) => {
                    result.our_text = r.text;
                    result.pages_failed = r.pages_failed;
                    result.glyphs = r.glyphs;
                    result.unmapped = r.unmapped_glyphs;
                }
                Err(e) => result.outcome = Outcome::Failed(bucket(&e)),
            }
            if result.our_pages.is_none() && result.outcome == Outcome::Opened {
                result.outcome = Outcome::Failed("page tree unreadable".into());
            }
        }
        Err(e) => result.outcome = Outcome::Failed(bucket(&e)),
    }
    result.our_time = started.elapsed();
    result
}

fn bucket(error: &PdfError) -> String {
    match error {
        PdfError::Encrypted => "encrypted".into(),
        PdfError::Malformed(why) => format!("malformed: {why}"),
        PdfError::Unsupported(what) => format!("unsupported: {what}"),
        PdfError::LimitExceeded(what) => format!("limit: {what}"),
    }
}

fn collect_pdfs(root: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(root) else {
        return;
    };
    let mut paths: Vec<PathBuf> = entries.filter_map(Result::ok).map(|e| e.path()).collect();
    paths.sort();
    for path in paths {
        if path.is_dir() {
            collect_pdfs(&path, out);
        } else if path.extension().is_some_and(|e| e == "pdf") {
            out.push(path);
        }
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.first().map(String::as_str) == Some("--one") {
        let path = args.get(1).map(PathBuf::from).unwrap_or_default();
        let result = analyse(&path);
        println!(
            "{} pages={:?} chars={}",
            result.name,
            result.our_pages,
            result.our_text.len()
        );
        return;
    }
    if args.first().map(String::as_str) == Some("--text") {
        let bytes =
            std::fs::read(args.get(1).map(PathBuf::from).unwrap_or_default()).unwrap_or_default();
        match Document::open(bytes).and_then(|doc| doc.text(TEXT_LIMIT)) {
            Ok(text) => println!("{text}"),
            Err(e) => eprintln!("{e}"),
        }
        return;
    }
    if args.first().map(String::as_str) == Some("--cer") {
        let read = |i: usize| {
            std::fs::read_to_string(args.get(i).map(PathBuf::from).unwrap_or_default())
                .unwrap_or_default()
        };
        let (a, b) = (read(1), read(2));
        let rate = cer::rate(&cer::collapse_whitespace(&a), &cer::collapse_whitespace(&b));
        let rate_ws = cer::rate(&cer::strip_whitespace(&a), &cer::strip_whitespace(&b));
        println!("{rate:.6} {rate_ws:.6}");
        return;
    }
    let measure_memory = args.iter().any(|a| a == "--memory");
    let verbose = args.iter().any(|a| a == "--verbose");
    let mut groups: BTreeMap<String, Vec<PathBuf>> = BTreeMap::new();
    for arg in args.iter().filter(|a| !a.starts_with("--")) {
        let path = PathBuf::from(arg);
        let mut files = Vec::new();
        if path.is_dir() {
            collect_pdfs(&path, &mut files);
        } else if let Ok(list) = std::fs::read_to_string(&path) {
            files.extend(
                list.lines()
                    .filter(|l| !l.trim().is_empty())
                    .map(PathBuf::from),
            );
        }
        let label = path
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_default();
        groups.insert(label, files);
    }
    let exe = std::env::current_exe().unwrap_or_default();
    for (label, files) in &groups {
        let mut results = Vec::new();
        for path in files {
            let mut result = analyse(path);
            let oracle = oracle::run(path);
            result.oracle_pages = oracle.pages;
            result.oracle_images = oracle.page1_images;
            result.oracle_text = oracle.text;
            result.oracle_time = oracle.text_time;
            result.truth = std::fs::read_to_string(path.with_extension("txt")).ok();
            if measure_memory {
                result.peak_rss = oracle::peak_rss(&exe, path);
            }
            results.push(result);
        }
        report::print(label, &results, verbose);
    }
}
