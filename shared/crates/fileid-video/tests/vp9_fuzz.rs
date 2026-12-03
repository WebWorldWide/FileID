//! Seeded mutation fuzzing of the VP9 key-frame decoder: no panics, bounded time, bounded allocations.
//!
//! Seeds are the first frame of every fixture stream and of every rewritten-header stream. Mutants flip bits,
//! truncate, splice frames together, and rewrite header bytes and the tile-size fields.

mod common;

use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use fileid_video::codec::vp9::{decode_frame, decode_planes, header};
use fileid_video::demux::{self, Stop};
use fileid_video::io::BoundedReader;

const MAX_ALLOCATION: usize = 256 * 1024 * 1024;
const MAX_CALL_TIME: Duration = Duration::from_secs(if cfg!(debug_assertions) { 30 } else { 3 });
const MAX_SEED_BYTES: usize = 70_000;

static LARGEST_ALLOCATION: AtomicUsize = AtomicUsize::new(0);

struct CountingAllocator;

// SAFETY: every method forwards to `System` with the caller's layout unchanged; the only addition is a relaxed
// atomic max update, which cannot affect allocation validity.
#[allow(unsafe_code)]
unsafe impl GlobalAlloc for CountingAllocator {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        LARGEST_ALLOCATION.fetch_max(layout.size(), Ordering::Relaxed);
        unsafe { System.alloc(layout) }
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        LARGEST_ALLOCATION.fetch_max(layout.size(), Ordering::Relaxed);
        unsafe { System.alloc_zeroed(layout) }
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

fn mutate(rng: &mut Rng, base: &[u8], donor: &[u8], header_len: usize) -> Vec<u8> {
    let mut data = base.to_vec();
    if data.is_empty() {
        return data;
    }
    match rng.below(9) {
        0 | 1 => {
            for _ in 0..=rng.below(8) {
                let at = rng.below(data.len());
                data[at] ^= 1 << rng.below(8);
            }
        }
        2 => {
            let at = rng.below(data.len());
            data[at] = rng.next() as u8;
        }
        3 => data.truncate(rng.below(data.len() + 1)),
        4 => {
            for _ in 0..=rng.below(3) {
                let at = rng.below(header_len.min(data.len()));
                data[at] = rng.next() as u8;
            }
        }
        5 => {
            let from = rng.below(data.len());
            let len = rng.below(data.len() - from + 1);
            data[from..from + len].fill(if rng.below(2) == 0 { 0 } else { 0xFF });
        }
        6 => {
            let at = rng.below(data.len());
            let take = rng.below(donor.len() + 1);
            data.truncate(at);
            data.extend_from_slice(&donor[..take]);
        }
        7 => {
            for _ in 0..=rng.below(2) {
                let at = rng.below(header_len.min(data.len()));
                data[at] ^= 1 << rng.below(8);
            }
        }
        _ => {
            let keep = rng.below(header_len.min(data.len()) + 1);
            data.truncate(keep);
            let take = rng.below(donor.len() + 1);
            data.extend_from_slice(&donor[donor.len() - take..]);
        }
    }
    data
}

struct Seed {
    name: String,
    frame: Vec<u8>,
    header_len: usize,
}

fn seeds() -> Vec<Seed> {
    let mut seeds = Vec::new();
    let fixtures = common::vp9_fixture_dir();
    let mut names: Vec<_> = std::fs::read_dir(&fixtures)
        .unwrap()
        .filter_map(|e| e.ok()?.file_name().into_string().ok())
        .filter(|n| n.ends_with(".webm"))
        .collect();
    names.sort();
    for name in names {
        let mut reader =
            BoundedReader::new(std::fs::File::open(fixtures.join(&name)).unwrap()).unwrap();
        let index = demux::index(&mut reader, Stop::Never).unwrap();
        let data = demux::read_sample(&mut reader, &index, &index.samples[0]).unwrap();
        let frames = fileid_video::codec::vp9::split_superframe(&data).unwrap();
        seeds.push(seed(name, frames[0]));
    }
    let mutants = common::vp9_mutant_dir();
    let mut names: Vec<_> = std::fs::read_dir(&mutants)
        .unwrap()
        .filter_map(|e| e.ok()?.file_name().into_string().ok())
        .filter(|n| n.ends_with(".ivf"))
        .collect();
    names.sort();
    for name in names {
        let bytes = std::fs::read(mutants.join(&name)).unwrap();
        let len = u32::from_le_bytes(bytes[32..36].try_into().unwrap()) as usize;
        seeds.push(seed(name, &bytes[44..44 + len]));
    }
    seeds.retain(|s| s.frame.len() <= MAX_SEED_BYTES);
    assert!(seeds.len() > 100);
    seeds
}

fn seed(name: String, frame: &[u8]) -> Seed {
    let header_len = header::parse(frame).map_or(32, |h| h.uncompressed_size + 8);
    Seed {
        name,
        frame: frame.to_vec(),
        header_len,
    }
}

fn mutants() -> usize {
    std::env::var("FUZZ_ITERATIONS")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(if cfg!(debug_assertions) {
            3_000
        } else {
            120_000
        })
}

fn decode_checked(label: &str, data: &[u8]) {
    let started = Instant::now();
    let _ = decode_frame(data);
    let _ = decode_planes(data);
    assert!(
        started.elapsed() < MAX_CALL_TIME,
        "{label}: took {:?}",
        started.elapsed()
    );
}

#[test]
fn corrupted_frames_never_panic_hang_or_over_allocate() {
    let seeds = seeds();
    let total = mutants();
    let mut rng = Rng(0x9E37_79B9_7F4A_7C15);
    for i in 0..total {
        let seed = &seeds[rng.below(seeds.len())];
        let donor = &seeds[rng.below(seeds.len())].frame;
        let mut data = mutate(&mut rng, &seed.frame, donor, seed.header_len);
        if rng.below(4) == 0 {
            data = mutate(&mut rng, &data, donor, seed.header_len);
        }
        if data.is_empty() {
            continue;
        }
        decode_checked(&format!("{} #{i}", seed.name), &data);
    }
    let largest = LARGEST_ALLOCATION.load(Ordering::Relaxed);
    eprintln!("{total} mutants, largest allocation {largest} bytes");
    assert!(
        largest <= MAX_ALLOCATION,
        "largest single allocation was {largest} bytes"
    );
}

#[test]
fn random_bytes_as_frames_are_safe() {
    let mut rng = Rng(0xD1B5_4A32_D192_ED03);
    for i in 0..mutants() / 10 {
        let len = 1 + rng.below(300);
        let mut data: Vec<u8> = (0..len).map(|_| rng.next() as u8).collect();
        if rng.below(2) == 0 {
            data[0] = 0x82 | (rng.next() as u8 & 0x3c);
        }
        decode_checked(&format!("random #{i}"), &data);
    }
}

#[test]
fn every_seed_decodes_before_mutation() {
    for seed in seeds() {
        decode_frame(&seed.frame).unwrap_or_else(|e| panic!("{}: {e}", seed.name));
    }
}
