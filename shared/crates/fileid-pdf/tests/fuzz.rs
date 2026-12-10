//! Std-only mutation fuzzer and resource-bomb checks.
//!
//! Every mutant must open or fail without panicking, finish in under two seconds and keep peak
//! allocation under 512 MB. Files in `tests/regressions` are replayed first. Run longer with `FILEID_PDF_FUZZ_MUTANTS=1000000`; replay with
//! `FILEID_PDF_FUZZ_SEED`. One test function runs everything because the allocator counter is global.

use std::alloc::{GlobalAlloc, Layout, System};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use fileid_pdf::testkit::{PdfBuilder, text_pdf, zlib_stored};

mod common;
use common::{Rng, exercise, mutate};

struct Counting;

static CURRENT: AtomicUsize = AtomicUsize::new(0);
static PEAK: AtomicUsize = AtomicUsize::new(0);

// SAFETY: every method forwards to `System` with the caller's layout unchanged and only adds
// counter updates, so the allocator contract is exactly `System`'s.
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let ptr = unsafe { System.alloc(layout) };
        if !ptr.is_null() {
            let now = CURRENT.fetch_add(layout.size(), Ordering::Relaxed) + layout.size();
            PEAK.fetch_max(now, Ordering::Relaxed);
        }
        ptr
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        CURRENT.fetch_sub(layout.size(), Ordering::Relaxed);
        unsafe { System.dealloc(ptr, layout) }
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        let out = unsafe { System.realloc(ptr, layout, new_size) };
        if !out.is_null() {
            if new_size >= layout.size() {
                let now = CURRENT.fetch_add(new_size - layout.size(), Ordering::Relaxed) + new_size
                    - layout.size();
                PEAK.fetch_max(now, Ordering::Relaxed);
            } else {
                CURRENT.fetch_sub(layout.size() - new_size, Ordering::Relaxed);
            }
        }
        out
    }
}

#[global_allocator]
static ALLOCATOR: Counting = Counting;

const MAX_PEAK_BYTES: usize = 512 << 20;
const MAX_TIME: Duration = Duration::from_secs(2);

fn seeds() -> Vec<Vec<u8>> {
    let mut seeds = vec![text_pdf(&["Hello world", "Second page"])];
    let mut b = PdfBuilder::default();
    let cat = b.reserve();
    let tree = b.reserve();
    let font = b.reserve();
    let cmap = b.add_stream("", b"1 begincodespacerange <0000> <FFFF> endcodespacerange 1 beginbfrange <0001> <0003> <0041> endbfrange");
    b.set(font, format!("<< /Type /Font /Subtype /Type0 /Encoding /Identity-H /DescendantFonts [] /ToUnicode {cmap} 0 R >>"));
    let form = b.add_stream(
        "/Type /XObject /Subtype /Form /Resources << /Font << /F1 3 0 R >> >>",
        b"BT /F1 9 Tf (\x00\x01\x00\x02) Tj ET",
    );
    let flate = b.add_stream(
        "/Filter /FlateDecode",
        &zlib_stored(b"BT /F1 9 Tf 10 10 Td [(\x00\x01) -400 (\x00\x03)] TJ ET /Fm Do"),
    );
    let page = b.add(format!(
        "<< /Type /Page /Parent {tree} 0 R /MediaBox [0 0 200 200] /Rotate 90 /Resources << /Font << /F1 {font} 0 R >> /XObject << /Fm {form} 0 R >> >> /Contents [{flate} 0 R] >>"
    ));
    b.set(
        tree,
        format!("<< /Type /Pages /Kids [{page} 0 R] /Count 1 >>"),
    );
    b.set(cat, format!("<< /Type /Catalog /Pages {tree} 0 R >>"));
    let all: Vec<u32> = (1..=b.object_count() as u32).collect();
    seeds.push(b.classic(cat));
    seeds.push(b.with_object_stream(cat, &all));
    seeds.push(b.with_xref_stream(cat));
    for name in [
        "rc4_40_r2.pdf",
        "macos_rc4_128.pdf",
        "macos_aes128.pdf",
        "aes256_r5.pdf",
    ] {
        let path = format!("{}/tests/encrypted/{name}", env!("CARGO_MANIFEST_DIR"));
        seeds.push(std::fs::read(path).unwrap());
    }
    if let Ok(dir) = std::env::var("FILEID_PDF_CORPUS") {
        let mut found: Vec<_> = std::fs::read_dir(format!("{dir}/synthetic"))
            .into_iter()
            .flatten()
            .flatten()
            .map(|e| e.path())
            .collect();
        found.sort();
        for path in found
            .iter()
            .filter(|p| p.extension().is_some_and(|e| e == "pdf"))
            .take(40)
        {
            if let Ok(bytes) = std::fs::read(path)
                && bytes.len() < 60_000
            {
                seeds.push(bytes);
            }
        }
    }
    seeds
}

fn run_checked(label: &str, bytes: Vec<u8>) -> Result<(), String> {
    PEAK.store(CURRENT.load(Ordering::Relaxed), Ordering::Relaxed);
    let baseline = CURRENT.load(Ordering::Relaxed);
    let started = Instant::now();
    let outcome = catch_unwind(AssertUnwindSafe(|| exercise(bytes)));
    let elapsed = started.elapsed();
    let peak = PEAK.load(Ordering::Relaxed).saturating_sub(baseline);
    if outcome.is_err() {
        return Err(format!("{label}: panicked"));
    }
    if elapsed > MAX_TIME {
        return Err(format!("{label}: took {elapsed:?}"));
    }
    if peak > MAX_PEAK_BYTES {
        return Err(format!("{label}: peak allocation {} MB", peak >> 20));
    }
    Ok(())
}

fn save_failure(bytes: &[u8], label: &str) {
    if let Ok(dir) = std::env::var("FILEID_PDF_FUZZ_SAVE") {
        let name: String = label
            .chars()
            .map(|c| if c.is_alphanumeric() { c } else { '_' })
            .collect();
        let _ = std::fs::write(format!("{dir}/{name}.pdf"), bytes);
    }
}

fn bombs() -> Vec<(&'static str, Vec<u8>)> {
    let mut out = Vec::new();
    let mut deep_object = PdfBuilder::default();
    let cat = deep_object.add(format!(
        "<< /Type /Catalog /Pages 2 0 R /Deep {} >>",
        "[".repeat(100_000)
    ));
    deep_object.add("<< /Type /Pages /Kids [] /Count 0 >>");
    out.push(("100k nested arrays in an object", deep_object.classic(cat)));

    let mut deep_content = PdfBuilder::default();
    let cat = deep_content.add("<< /Type /Catalog /Pages 2 0 R >>");
    deep_content.add("<< /Type /Pages /Kids [3 0 R] /Count 1 >>");
    let content = deep_content.add_stream("", "[".repeat(200_000).as_bytes());
    deep_content.add(format!("<< /Type /Page /Contents {content} 0 R >>"));
    out.push((
        "200k nested arrays in a content stream",
        deep_content.classic(cat),
    ));

    let mut huge_length = PdfBuilder::default();
    let cat = huge_length.add("<< /Type /Catalog /Pages 2 0 R >>");
    huge_length.add("<< /Type /Pages /Kids [3 0 R] /Count 1 >>");
    huge_length.add("<< /Type /Page /Contents 4 0 R >>");
    huge_length.add("<< /Length 1000000000 >>\nstream\nBT ET\nendstream");
    out.push(("1e9 stream length", huge_length.classic(cat)));

    let mut flate_bomb = PdfBuilder::default();
    let cat = flate_bomb.add("<< /Type /Catalog /Pages 2 0 R >>");
    flate_bomb.add("<< /Type /Pages /Kids [3 0 R] /Count 1 >>");
    flate_bomb.add("<< /Type /Page /Contents 4 0 R >>");
    let zeros = vec![0u8; 300 << 20];
    let packed = miniz_oxide::deflate::compress_to_vec_zlib(&zeros, 9);
    drop(zeros);
    flate_bomb.add_stream("/Filter /FlateDecode", &packed);
    out.push(("flate bomb of 300 MB", flate_bomb.classic(cat)));

    out.push((
        "xref Prev loop",
        b"%PDF-1.4\n1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n2 0 obj\n<< /Type /Pages /Kids [] >>\nendobj\nxref\n0 1\n0000000000 65535 f \ntrailer\n<< /Size 3 /Root 1 0 R /Prev 63 >>\nstartxref\n63\n%%EOF\n".to_vec(),
    ));

    let mut cycle = PdfBuilder::default();
    let cat = cycle.add("<< /Type /Catalog /Pages 2 0 R >>");
    cycle.add("<< /Type /Pages /Kids [2 0 R 2 0 R 3 0 R] /Count 3 >>");
    cycle.add("<< /Type /Page /Parent 2 0 R >>");
    out.push(("page tree cycle", cycle.classic(cat)));

    let mut recursion = PdfBuilder::default();
    let cat = recursion.add("<< /Type /Catalog /Pages 2 0 R >>");
    recursion.add("<< /Type /Pages /Kids [3 0 R] /Count 1 >>");
    recursion.add("<< /Type /Page /Resources << /XObject << /A 4 0 R >> >> /Contents 5 0 R >>");
    recursion.add_stream(
        "/Type /XObject /Subtype /Form /Resources << /XObject << /A 4 0 R >> >>",
        b"/A Do /A Do /A Do",
    );
    recursion.add_stream("", b"/A Do");
    out.push(("form XObject that draws itself", recursion.classic(cat)));

    let mut counts = PdfBuilder::default();
    let cat = counts.add("<< /Type /Catalog /Pages 2 0 R >>");
    counts.add("<< /Type /Pages /Kids [] /Count 0 >>");
    let mut bytes = counts.classic(cat);
    let at = bytes.windows(6).position(|w| w == b"0 3\n00").unwrap_or(0);
    bytes.splice(at + 2..at + 3, b"999999999".iter().copied());
    out.push(("xref subsection with a huge count", bytes));
    out
}

fn saved_regressions() -> Vec<(String, Vec<u8>)> {
    let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/regressions");
    std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| {
            (
                e.file_name().to_string_lossy().into_owned(),
                std::fs::read(e.path()).unwrap_or_default(),
            )
        })
        .collect()
}

#[test]
fn regressions_bombs_and_mutants_stay_bounded() {
    let mutants: usize = std::env::var("FILEID_PDF_FUZZ_MUTANTS")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(30_000);
    let seed: u64 = std::env::var("FILEID_PDF_FUZZ_SEED")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(0x5EED_F00D_1234_5678);
    let mut failures = Vec::new();

    let fixed_cases = saved_regressions();
    let cases = bombs()
        .into_iter()
        .map(|(name, bytes)| (name.to_string(), bytes))
        .chain(fixed_cases);
    for (name, bytes) in cases {
        if let Err(why) = run_checked(&name, bytes.clone()) {
            save_failure(&bytes, &name);
            failures.push(why);
        }
    }

    let seeds = seeds();
    let mut rng = Rng(seed);
    let quiet = std::panic::take_hook();
    std::panic::set_hook(Box::new(|_| {}));
    for index in 0..mutants {
        let base = &seeds[rng.below(seeds.len())];
        let mutant = mutate(&mut rng, base);
        let label = format!("seed {seed} mutant {index}");
        save_failure(&mutant, "current");
        if let Err(why) = run_checked(&label, mutant.clone()) {
            save_failure(&mutant, &label);
            failures.push(why);
            if failures.len() >= 10 {
                break;
            }
        }
    }
    std::panic::set_hook(quiet);
    assert!(
        failures.is_empty(),
        "{} failures:\n{}",
        failures.len(),
        failures.join("\n")
    );
}
