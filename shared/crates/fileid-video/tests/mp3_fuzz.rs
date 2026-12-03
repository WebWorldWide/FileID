//! Seeded mutation fuzzing of the MPEG audio decoder: no panics, bounded time, bounded allocations, finite output.
//!
//! Seeds are valid Layer I, II and III streams of every version, mode and block type, plus an ID3-tagged file. A mutant
//! is one corrupted file decoded whole, one corrupted frame decoded after its neighbours, or random bytes.

mod common;

use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use common::{mp3_gen, mpeg12_gen};
use fileid_video::audio::mp3::{self, Decoder};

const MAX_ALLOCATION: usize = 64 * 1024 * 1024;
const MAX_CALL_TIME: Duration = Duration::from_secs(2);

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

fn mutate(rng: &mut Rng, base: &[u8], donor: &[u8]) -> Vec<u8> {
    let mut data = base.to_vec();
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
            let at = rng.below(data.len().min(8));
            data[at] = rng.next() as u8;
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
            let at = rng.below(data.len());
            let by = rng.below(data.len() - at);
            data[at..].rotate_left(by);
            for _ in 0..rng.below(4) {
                let at = rng.below(data.len());
                data[at] = rng.next() as u8;
            }
        }
        _ => {
            // Side-information area of a frame: the bytes right after the header carry every size and table choice.
            for _ in 0..=rng.below(6) {
                let at = 4 + rng.below(32.min(data.len().saturating_sub(4)).max(1));
                if at < data.len() {
                    data[at] = rng.next() as u8;
                }
            }
        }
    }
    if data.is_empty() {
        data.push(0xFF);
    }
    data
}

fn l3(version: usize, slot: usize, bitrate: usize, mode: usize, seed: u64) -> Vec<u8> {
    mp3_gen::generate(&mp3_gen::Options {
        version,
        rate_slot: slot,
        bitrate_index: bitrate,
        mode,
        frames: 10,
        seed,
        ..mp3_gen::Options::default()
    })
}

fn l12(layer: u8, version: usize, slot: usize, bitrate: usize, mode: usize, seed: u64) -> Vec<u8> {
    mpeg12_gen::generate(&mpeg12_gen::Options {
        layer,
        version,
        rate_slot: slot,
        bitrate_index: bitrate,
        mode,
        mode_ext: (seed % 4) as u8,
        frames: 6,
        seed,
    })
}

fn seeds() -> Vec<Vec<u8>> {
    let mut seeds = Vec::new();
    for version in 0..3 {
        for (n, mode) in [0, 1, 3].into_iter().enumerate() {
            let seed = (version * 10 + n + 1) as u64;
            seeds.push(l3(
                version,
                n % 3,
                if version == 0 { 9 } else { 8 },
                mode,
                seed,
            ));
            seeds.push(l12(1, version, n % 3, 6, mode, seed));
            seeds.push(l12(2, version, n % 3, 6, mode, seed));
        }
    }
    let mut tagged = b"ID3\x03\x00\x00\x00\x00\x00\x20".to_vec();
    tagged.extend_from_slice(&[0; 32]);
    tagged.extend_from_slice(&l3(0, 0, 9, 1, 99));
    seeds.push(tagged);
    seeds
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

fn check_output(label: &str, started: Instant, out: &[f32]) {
    assert!(
        started.elapsed() < MAX_CALL_TIME,
        "{label}: took {:?}",
        started.elapsed()
    );
    assert!(
        out.iter().all(|v| v.is_finite()),
        "{label}: non-finite output"
    );
}

#[test]
fn corrupted_files_never_panic_hang_or_over_allocate() {
    let seeds = seeds();
    let total = mutants();
    let mut rng = Rng(0x9E37_79B9_7F4A_7C15);
    for i in 0..total {
        let base = &seeds[rng.below(seeds.len())];
        let donor = &seeds[rng.below(seeds.len())];
        let data = mutate(&mut rng, base, donor);
        let started = Instant::now();
        let label = format!("file #{i}");
        if let Ok((_, samples)) = mp3::decode_f32(&data, 0, u64::MAX) {
            check_output(&label, started, &samples);
        }
        if rng.below(4) == 0 {
            let from = rng.next() % 20_000;
            if let Ok((_, samples)) = mp3::decode_f32(&data, from, 1 + rng.next() % 5_000) {
                check_output(&label, started, &samples);
            }
        }
        let _ = mp3::is_mpeg_audio(&data);
    }
    let largest = LARGEST_ALLOCATION.load(Ordering::Relaxed);
    assert!(
        largest <= MAX_ALLOCATION,
        "largest single allocation was {largest} bytes"
    );
}

#[test]
fn corrupted_packets_decoded_with_state_are_safe() {
    let seeds = seeds();
    let mut rng = Rng(0xD1B5_4A32_D192_ED03);
    for i in 0..mutants() / 2 {
        let stream = &seeds[rng.below(seeds.len())];
        let donor = &seeds[rng.below(seeds.len())];
        let mut decoder = Decoder::new();
        let mut out = Vec::new();
        let start = mp3::id3v2_len(stream);
        let frames: Vec<&[u8]> = stream[start..].chunks(417).collect();
        for k in 0..1 + rng.below(4) {
            let packet = if rng.below(6) == 0 {
                (0..1 + rng.below(600)).map(|_| rng.next() as u8).collect()
            } else {
                {
                    let pick = (rng.below(frames.len()) + k) % frames.len();
                    mutate(&mut rng, frames[pick], donor)
                }
            };
            let started = Instant::now();
            out.clear();
            let _ = decoder.decode_packet(&packet, &mut out);
            let _ = decoder.decode_frame(&packet, &mut out);
            check_output(&format!("packet #{i}.{k}"), started, &out);
            assert!(
                out.len() <= (packet.len() / 20 + 1) * 2304 * 2,
                "packet #{i}.{k}: {} samples from {} bytes",
                out.len(),
                packet.len()
            );
        }
    }
}

#[test]
fn random_bytes_are_safe() {
    let mut rng = Rng(0xA076_1D64_78BD_642F);
    for i in 0..mutants() / 10 {
        let len = 1 + rng.below(2000);
        let mut data: Vec<u8> = (0..len).map(|_| rng.next() as u8).collect();
        if rng.below(2) == 0 {
            for at in (0..len.saturating_sub(4)).step_by(417) {
                data[at] = 0xFF;
                data[at + 1] = 0xFB;
            }
        }
        let started = Instant::now();
        if let Ok((_, samples)) = mp3::decode_f32(&data, 0, u64::MAX) {
            check_output(&format!("random #{i}"), started, &samples);
        }
    }
}
