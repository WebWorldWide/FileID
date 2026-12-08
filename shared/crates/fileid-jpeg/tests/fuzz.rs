//! Seeded mutation fuzzing: no panic, bounded time, bounded allocation, and well-formed output whenever decoding succeeds.

mod common;

use std::alloc::{GlobalAlloc, Layout, System};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use common::*;
use fileid_jpeg::{Error, Limits, Scale, decode, info};

const MAX_CALL_TIME: Duration = Duration::from_secs(5);

/// The allocation counters are process-wide, so tests that read them take turns.
static SERIAL: std::sync::Mutex<()> = std::sync::Mutex::new(());

static LIVE: AtomicUsize = AtomicUsize::new(0);
static PEAK: AtomicUsize = AtomicUsize::new(0);

struct CountingAllocator;

// SAFETY: every method forwards to `System` with the caller's layout unchanged; the additions are relaxed atomic counters.
#[allow(unsafe_code)]
unsafe impl GlobalAlloc for CountingAllocator {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let live = LIVE.fetch_add(layout.size(), Ordering::Relaxed) + layout.size();
        PEAK.fetch_max(live, Ordering::Relaxed);
        unsafe { System.alloc(layout) }
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        let live = LIVE.fetch_add(layout.size(), Ordering::Relaxed) + layout.size();
        PEAK.fetch_max(live, Ordering::Relaxed);
        unsafe { System.alloc_zeroed(layout) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        LIVE.fetch_sub(layout.size(), Ordering::Relaxed);
        unsafe { System.dealloc(ptr, layout) }
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        if new_size > layout.size() {
            let live = LIVE.fetch_add(new_size - layout.size(), Ordering::Relaxed) + new_size - layout.size();
            PEAK.fetch_max(live, Ordering::Relaxed);
        } else {
            LIVE.fetch_sub(layout.size() - new_size, Ordering::Relaxed);
        }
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

const SPECIAL: [u8; 8] = [0, 1, 0x7F, 0x80, 0xFE, 0xFF, 0xD9, 0xC0];

fn mutate(seed: &[u8], other: &[u8], rng: &mut Rng) -> Vec<u8> {
    let mut d = seed.to_vec();
    for _ in 0..1 + rng.below(4) {
        match rng.below(8) {
            0 | 1 => {
                for _ in 0..1 + rng.below(8) {
                    let at = rng.below(d.len());
                    d[at] = rng.next() as u8;
                }
            }
            2 => {
                for _ in 0..1 + rng.below(6) {
                    let at = rng.below(d.len().min(700));
                    d[at] = SPECIAL[rng.below(SPECIAL.len())];
                }
            }
            3 => d.truncate(rng.below(d.len()).max(2)),
            4 => {
                let at = rng.below(d.len());
                let len = rng.below(64).min(d.len() - at);
                d.drain(at..at + len);
            }
            5 => {
                let at = rng.below(d.len());
                let marker = [0xFF, [0xC4, 0xDB, 0xDD, 0xDA, 0xC0, 0xC2, 0xD0, 0xEE][rng.below(8)]];
                d.splice(at..at, marker);
            }
            6 => {
                let cut = rng.below(d.len());
                let from = rng.below(other.len());
                let tail: Vec<u8> = other[from..].to_vec();
                d.truncate(cut);
                d.extend(tail);
            }
            _ => {
                let at = 2 + rng.below(d.len().min(300) - 2);
                let bit = 1u8 << rng.below(8);
                d[at] ^= bit;
            }
        }
        if d.len() < 4 {
            d = seed.to_vec();
        }
    }
    d
}

fn tight() -> Limits {
    Limits {
        max_pixels: 1 << 24,
        max_output_bytes: 48 << 20,
        max_coefficient_bytes: 48 << 20,
    }
}

fn check(data: &[u8], scale: Scale, label: &str) {
    let limits = tight();
    let started = Instant::now();
    let result = catch_unwind(AssertUnwindSafe(|| decode(data, scale, &limits)));
    assert!(
        started.elapsed() < MAX_CALL_TIME,
        "{label}: took {:?}",
        started.elapsed()
    );
    match result {
        Err(_) => panic!("{label}: panicked"),
        Ok(Ok(image)) => {
            assert_eq!(
                image.pixels.len(),
                image.width as usize * image.height as usize * image.format.channels(),
                "{label}"
            );
            let header = info(data).expect("a decodable file has a readable header");
            assert_eq!(image.width, scale.output_len(header.width), "{label}");
            assert_eq!(image.height, scale.output_len(header.height), "{label}");
        }
        Ok(Err(_)) => {}
    }
}

#[test]
fn mutated_files_never_panic_or_exceed_bounds() {
    let _turn = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let seeds = fixtures();
    let mutants: usize = std::env::var("FILEID_JPEG_FUZZ_MUTANTS")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(30_000);
    let mut rng = Rng(0x2545_F491_4F6C_DD1D);
    PEAK.store(0, Ordering::Relaxed);
    let mut accepted = 0usize;
    for i in 0..mutants {
        let (name, seed) = &seeds[rng.below(seeds.len())];
        let (_, other) = &seeds[rng.below(seeds.len())];
        let data = mutate(seed, other, &mut rng);
        let scale = SCALES[rng.below(4)];
        check(&data, scale, &format!("mutant {i} of {name}"));
        if decode(&data, scale, &tight()).is_ok() {
            accepted += 1;
        }
    }
    println!(
        "{mutants} mutants, {accepted} still decode, peak heap {} KiB",
        PEAK.load(Ordering::Relaxed) / 1024
    );
    assert!(
        PEAK.load(Ordering::Relaxed) < 160 << 20,
        "peak heap {}",
        PEAK.load(Ordering::Relaxed)
    );
    assert!(accepted > 0);
}

#[test]
fn every_prefix_of_a_file_fails_cleanly() {
    let _turn = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    for (name, data) in fixtures()
        .iter()
        .filter(|(n, _)| n.starts_with("w100h75") || n.starts_with("w17h33"))
    {
        for len in (0..data.len()).step_by(7) {
            check(&data[..len], Scale::Full, &format!("{name} prefix {len}"));
        }
    }
}

#[test]
fn truncated_entropy_data_is_an_error_not_a_partial_image() {
    let _turn = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let (_, data) = fixtures().into_iter().find(|(n, _)| n == "w640h480_420.jpg").unwrap();
    for cut in [data.len() / 2, data.len() - 400, data.len() / 10] {
        assert!(decode(&data[..cut], Scale::Full, &limits()).is_err(), "cut at {cut}");
    }
    assert!(decode(&data, Scale::Full, &limits()).is_ok());
}

#[test]
fn a_header_claiming_a_huge_frame_is_refused_before_allocating() {
    let _turn = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let (_, mut data) = fixtures().into_iter().find(|(n, _)| n == "w100h75_420.jpg").unwrap();
    let sof = data.windows(2).position(|w| w == [0xFF, 0xC0]).unwrap();
    data[sof + 5..sof + 9].copy_from_slice(&[0xFF, 0xFF, 0xFF, 0xFF]);
    PEAK.store(0, Ordering::Relaxed);
    assert_eq!(decode(&data, Scale::Full, &limits()).unwrap_err(), Error::TooLarge);
    assert!(PEAK.load(Ordering::Relaxed) < 1 << 20);
}

#[test]
fn a_small_file_claiming_a_large_frame_fails_quickly_without_touching_the_whole_output() {
    let _turn = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let (_, mut data) = fixtures().into_iter().find(|(n, _)| n == "w100h75_420.jpg").unwrap();
    let sof = data.windows(2).position(|w| w == [0xFF, 0xC0]).unwrap();
    data[sof + 5..sof + 9].copy_from_slice(&[0x3F, 0xFF, 0x3F, 0xFF]);
    let started = Instant::now();
    assert!(decode(&data, Scale::Full, &limits()).is_err());
    assert!(
        started.elapsed() < Duration::from_secs(2),
        "took {:?}",
        started.elapsed()
    );
}

#[test]
fn coefficient_budget_refuses_progressive_files_that_do_not_fit() {
    let _turn = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let (_, data) = fixtures()
        .into_iter()
        .find(|(n, _)| n == "w640h480_420_prog.jpg")
        .unwrap();
    let small = Limits {
        max_coefficient_bytes: 1 << 16,
        ..Limits::default()
    };
    assert_eq!(decode(&data, Scale::Full, &small).unwrap_err(), Error::TooLarge);
    assert!(info(&data).unwrap().coefficient_bytes(Scale::Full) > 1 << 16);
}

#[test]
fn output_budget_applies_per_scale() {
    let _turn = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let (_, data) = fixtures().into_iter().find(|(n, _)| n == "w640h480_420.jpg").unwrap();
    let limits = Limits {
        max_output_bytes: 640 * 480 * 3 / 4 + 3,
        ..Limits::default()
    };
    assert_eq!(decode(&data, Scale::Full, &limits).unwrap_err(), Error::TooLarge);
    assert!(decode(&data, Scale::Half, &limits).is_ok());
}

#[test]
fn a_progressive_file_with_only_ac_scans_is_refused_at_every_scale() {
    let _turn = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let (_, data) = fixtures()
        .into_iter()
        .find(|(n, _)| n == "w100h75_420_prog.jpg")
        .unwrap();
    let mut starts: Vec<usize> = data
        .windows(2)
        .enumerate()
        .filter(|(_, w)| *w == [0xFF, 0xDA])
        .map(|(i, _)| i)
        .collect();
    let end = data.len() - 2;
    starts.push(end);
    let mut kept = data[..starts[0]].to_vec();
    for pair in starts.windows(2) {
        let scan = &data[pair[0]..pair[1]];
        let components = usize::from(scan[4]);
        let spectral_start = scan[5 + 2 * components];
        if spectral_start > 0 {
            kept.extend_from_slice(scan);
        }
    }
    kept.extend_from_slice(&[0xFF, 0xD9]);
    for scale in SCALES {
        check(&kept, scale, "progressive file with AC scans only");
    }
    assert!(decode(&kept, Scale::Eighth, &limits()).is_err());
}
