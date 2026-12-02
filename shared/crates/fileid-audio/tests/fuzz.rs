//! Mutates the corpus and checks the reader never panics, never loops for long and never asks the
//! allocator for much more than the input holds. `FILEID_AUDIO_FUZZ=<count>` raises the mutant count
//! (run it with `--release`; the default keeps debug runs short).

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

struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    fn below(&mut self, n: usize) -> usize {
        (self.next() % n.max(1) as u64) as usize
    }
}

fn mutate(rng: &mut Rng, original: &[u8]) -> Vec<u8> {
    let mut b = original.to_vec();
    if b.is_empty() {
        return b;
    }
    match rng.below(8) {
        0 | 1 => {
            for _ in 0..=rng.below(4) {
                let i = rng.below(b.len());
                b[i] = rng.next() as u8;
            }
        }
        2 => {
            let limit = b.len().min(300);
            for _ in 0..=rng.below(3) {
                let i = rng.below(limit);
                b[i] = rng.next() as u8;
            }
        }
        3 => {
            let n = rng.below(b.len());
            b.truncate(n);
        }
        4 => {
            let i = rng.below(b.len());
            let n = 1 + rng.below(64);
            if rng.below(2) == 0 {
                let insert: Vec<u8> = (0..n).map(|_| rng.next() as u8).collect();
                b.splice(i..i, insert);
            } else {
                b.drain(i..(i + n).min(original.len()).min(b.len()));
            }
        }
        5 => {
            const VALUES: [[u8; 4]; 8] = [
                [0; 4],
                [255; 4],
                [0x7f, 255, 255, 255],
                [0x80, 0, 0, 0],
                [0, 0, 0, 1],
                [0, 0, 0, 8],
                [0, 0, 1, 0],
                [255, 255, 255, 254],
            ];
            let i = rng.below(b.len().saturating_sub(3).max(1));
            let v = VALUES[rng.below(8)];
            for (k, x) in v.iter().enumerate() {
                if i + k < b.len() {
                    b[i + k] = *x;
                }
            }
        }
        6 => {
            let i = rng.below(b.len());
            let j = rng.below(b.len());
            let chunk: Vec<u8> = b[j..(j + 1 + rng.below(200)).min(b.len())].to_vec();
            let end = (i + chunk.len()).min(b.len());
            let l = end - i;
            b[i..end].copy_from_slice(&chunk[..l]);
        }
        _ => {
            let i = rng.below(b.len());
            for k in 0..=rng.below(16) {
                if i + k < b.len() {
                    b[i + k] = 0;
                }
            }
        }
    }
    b
}

#[test]
fn mutated_corpus_files_never_panic_stall_or_over_allocate() {
    let count: usize = std::env::var("FILEID_AUDIO_FUZZ")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(30_000);
    let dir = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/corpus");
    let mut files: Vec<(String, Vec<u8>)> = std::fs::read_dir(dir)
        .unwrap()
        .map(|e| {
            let p = e.unwrap().path();
            (
                p.file_name().unwrap().to_string_lossy().into_owned(),
                std::fs::read(&p).unwrap(),
            )
        })
        .collect();
    files.sort();
    let mut rng = Rng(0x9e37_79b9_7f4a_7c15);
    let mut slowest = Duration::ZERO;
    let mut with_tags = 0usize;
    for n in 0..count {
        let (name, original) = &files[n % files.len()];
        let mutant = mutate(&mut rng, original);
        LARGEST.store(0, Ordering::Relaxed);
        let start = Instant::now();
        let tags = std::panic::catch_unwind(|| fileid_audio::read_tags_from_slice(&mutant))
            .unwrap_or_else(|_| panic!("panic on a mutant of {name} (mutant {n})"));
        slowest = slowest.max(start.elapsed());
        let largest = LARGEST.load(Ordering::Relaxed);
        assert!(
            largest <= mutant.len() + 1_048_576 + 65_536,
            "a mutant of {name} (mutant {n}) asked for {largest} bytes at once; it holds {}",
            mutant.len()
        );
        with_tags += usize::from(!tags.is_empty());
    }
    assert!(slowest < Duration::from_secs(2), "slowest mutant took {slowest:?}");
    assert!(
        with_tags > count / 4,
        "only {with_tags} of {count} mutants still gave tags; the mutations are too destructive to test anything"
    );
}
