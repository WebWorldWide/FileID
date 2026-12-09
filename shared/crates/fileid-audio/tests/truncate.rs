//! Cuts every AIFF, CAF, Matroska/WebM and ID3v1 corpus file at every byte offset and checks the reader
//! never panics, never takes long and never asks the allocator for much more than the cut file holds.

use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

struct Tracking;

static LARGEST: AtomicUsize = AtomicUsize::new(0);

unsafe impl GlobalAlloc for Tracking {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        LARGEST.fetch_max(layout.size(), Ordering::Relaxed);
        unsafe { System.alloc(layout) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        unsafe { System.dealloc(ptr, layout) }
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        LARGEST.fetch_max(new_size, Ordering::Relaxed);
        unsafe { System.realloc(ptr, layout, new_size) }
    }
}

#[global_allocator]
static ALLOC: Tracking = Tracking;

fn wanted(name: &str) -> bool {
    let ext = name.rsplit('.').next().unwrap_or("");
    matches!(ext, "aiff" | "aifc" | "caf" | "mka" | "mkv" | "webm") || name.contains("id3v1")
}

#[test]
fn every_prefix_of_the_new_format_files_is_read_safely() {
    let dir = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/corpus");
    let mut files: Vec<(String, Vec<u8>)> = std::fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| wanted(&p.file_name().unwrap().to_string_lossy()))
        .map(|p| {
            (
                p.file_name().unwrap().to_string_lossy().into_owned(),
                std::fs::read(&p).unwrap(),
            )
        })
        .collect();
    files.sort();
    assert!(files.len() >= 30, "only {} files to cut", files.len());
    let mut slowest = Duration::ZERO;
    let mut cuts = 0usize;
    for (name, bytes) in &files {
        // Large ffmpeg files are cut at every offset near their ends and on a stride in between.
        let offsets: Vec<usize> = (0..=bytes.len())
            .filter(|&n| bytes.len() <= 4096 || n < 1024 || n + 1024 > bytes.len() || n % 61 == 0)
            .collect();
        for n in offsets {
            let cut = &bytes[..n];
            LARGEST.store(0, Ordering::Relaxed);
            let start = Instant::now();
            std::panic::catch_unwind(|| fileid_audio::read_tags_from_slice(cut))
                .unwrap_or_else(|_| panic!("panic on {name} cut to {n} bytes"));
            slowest = slowest.max(start.elapsed());
            let largest = LARGEST.load(Ordering::Relaxed);
            assert!(
                largest <= n + 1_048_576 + 65_536,
                "{name} cut to {n} bytes asked for {largest} bytes at once"
            );
            cuts += 1;
        }
    }
    assert!(slowest < Duration::from_secs(1), "slowest cut took {slowest:?}");
    assert!(cuts > 10_000);
}
