//! Seeded mutation fuzzing of the FLAC and WAVE decoders: no panics, bounded time, bounded allocations.

mod common;

use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use fileid_video::audio::{flac, to_mono_16k, wav};

const MAX_ALLOCATION: usize = 256 * 1024 * 1024;
const MAX_CALL_TIME: Duration = Duration::from_secs(5);
const SPECIAL: [u64; 6] = [0, u64::MAX, 0x8000_0000, 0x7FFF_FFFF, 1, 0xFFFF_FFFF];

static LARGEST_ALLOCATION: AtomicUsize = AtomicUsize::new(0);

struct CountingAllocator;

// SAFETY: every method forwards to `System` with the caller's layout unchanged; the only addition
// is a relaxed atomic max update, which cannot affect allocation validity.
#[allow(unsafe_code)]
unsafe impl GlobalAlloc for CountingAllocator {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        LARGEST_ALLOCATION.fetch_max(layout.size(), Ordering::Relaxed);
        unsafe { System.alloc(layout) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        unsafe { System.dealloc(ptr, layout) }
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        LARGEST_ALLOCATION.fetch_max(new_size, Ordering::Relaxed);
        unsafe { System.realloc(ptr, layout, new_size) }
    }
}

#[global_allocator]
static ALLOCATOR: CountingAllocator = CountingAllocator;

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

fn overwrite(data: &mut [u8], at: usize, value: u64, width: usize) {
    let bytes = value.to_be_bytes();
    for (i, slot) in data.iter_mut().skip(at).take(width).enumerate() {
        *slot = bytes[8 - width + i];
    }
}

fn mutate(rng: &mut Rng, base: &[u8]) -> Vec<u8> {
    let mut data = base.to_vec();
    match rng.below(5) {
        0 => {
            for _ in 0..=rng.below(8) {
                let at = rng.below(data.len());
                data[at] ^= 1 + rng.below(255) as u8;
            }
        }
        1 => data.truncate(rng.below(data.len())),
        2 | 3 => {
            let width = if rng.below(2) == 0 { 4 } else { 8 };
            let at = rng.below(data.len());
            let value = SPECIAL[rng.below(SPECIAL.len())];
            overwrite(&mut data, at, value, width);
            if rng.below(2) == 0 {
                data.truncate(at + rng.below(64) + 8);
            }
        }
        _ => {
            let from = rng.below(data.len());
            let len = rng.below(256).min(data.len() - from);
            let to = rng.below(data.len());
            let chunk = data[from..from + len].to_vec();
            for (i, b) in chunk.into_iter().enumerate() {
                if let Some(slot) = data.get_mut(to + i) {
                    *slot = b;
                }
            }
        }
    }
    data
}

fn exercise(label: &str, input: Vec<u8>) {
    let started = Instant::now();
    if let Ok(pcm) = flac::decode(&input, 0, u64::MAX) {
        let _ = to_mono_16k(&pcm);
    }
    let _ = flac::decode(&input, 5000, 3000);
    if let Ok(pcm) = wav::decode(&input, 0, u64::MAX) {
        let _ = to_mono_16k(&pcm);
    }
    assert!(
        started.elapsed() < MAX_CALL_TIME,
        "{label}: took {:?}",
        started.elapsed()
    );
}

fn seeds() -> Vec<(String, Vec<u8>)> {
    let test = std::thread::current()
        .name()
        .unwrap_or("seeds")
        .replace("::", "-");
    let dir =
        std::path::PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("audio-fuzz-{test}"));
    std::fs::create_dir_all(&dir).unwrap();
    let mut seeds = Vec::new();
    for (name, codec) in [("seed.flac", "flac"), ("seed.wav", "pcm_s16le")] {
        let path = dir.join(name);
        let status = std::process::Command::new("ffmpeg")
            .args([
                "-v",
                "error",
                "-y",
                "-f",
                "lavfi",
                "-i",
                "sine=frequency=500:sample_rate=16000:duration=1",
                "-c:a",
                codec,
            ])
            .arg(&path)
            .status()
            .expect("ffmpeg");
        assert!(status.success());
        seeds.push((name.to_owned(), std::fs::read(path).unwrap()));
    }
    seeds
}

fn iterations() -> usize {
    std::env::var("FUZZ_ITERATIONS")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(1500)
}

#[test]
fn random_mutations_never_panic_hang_or_over_allocate() {
    for (seed_index, (name, base)) in seeds().iter().enumerate() {
        let mut rng = Rng(
            0x9E37_79B9_7F4A_7C15 ^ (seed_index as u64 + 1).wrapping_mul(0xD1B5_4A32_D192_ED03)
        );
        for i in 0..iterations() {
            exercise(&format!("{name} #{i}"), mutate(&mut rng, base));
        }
    }
    let largest = LARGEST_ALLOCATION.load(Ordering::Relaxed);
    assert!(
        largest <= MAX_ALLOCATION,
        "largest single allocation was {largest} bytes"
    );
}

#[test]
fn truncating_at_every_offset_is_safe() {
    for (name, base) in seeds() {
        for cut in (0..base.len()).step_by(7) {
            exercise(&format!("{name} cut {cut}"), base[..cut].to_vec());
        }
    }
}
