//! Seeded mutation fuzzing of the Ogg reader and the Vorbis decoder: no panics, bounded time, bounded allocations.

mod common;

use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use common::vorbis_gen::{Options, Rng, generate};
use fileid_video::audio::{ogg, vorbis};

const MAX_ALLOCATION: usize = 256 * 1024 * 1024;
const MAX_CALL_TIME: Duration = Duration::from_secs(5);
const SPECIAL: [u64; 8] = [
    0,
    u64::MAX,
    0x8000_0000,
    0x7FFF_FFFF,
    1,
    0xFFFF_FFFF,
    0xFF,
    0x00FF_FFFF,
];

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

fn mutate(rng: &mut Rng, base: &[u8], header_len: usize) -> Vec<u8> {
    let mut data = base.to_vec();
    let target = |rng: &mut Rng, data: &[u8]| {
        if rng.chance(60) {
            rng.below(header_len.min(data.len()))
        } else {
            rng.below(data.len())
        }
    };
    match rng.below(7) {
        0 | 1 => {
            for _ in 0..=rng.below(6) {
                let at = target(rng, &data);
                data[at] ^= 1 << rng.below(8);
            }
        }
        2 => {
            for _ in 0..=rng.below(4) {
                let at = target(rng, &data);
                data[at] = rng.next() as u8;
            }
        }
        3 => data.truncate(rng.below(data.len())),
        4 => {
            let width = [1, 2, 3, 4][rng.below(4)];
            let at = target(rng, &data);
            let value = SPECIAL[rng.below(SPECIAL.len())].to_le_bytes();
            for (slot, byte) in data.iter_mut().skip(at).take(width).zip(value) {
                *slot = byte;
            }
        }
        5 => {
            let from = rng.below(data.len());
            let len = rng.below(128).min(data.len() - from);
            let chunk = data[from..from + len].to_vec();
            let to = rng.below(data.len());
            for (i, b) in chunk.into_iter().enumerate() {
                if let Some(slot) = data.get_mut(to + i) {
                    *slot = b;
                }
            }
        }
        _ => {
            let at = rng.below(data.len());
            let extra = rng.below(64);
            let filler: Vec<u8> = (0..extra).map(|_| rng.next() as u8).collect();
            data.splice(at..at, filler);
        }
    }
    data
}

/// Whether the decoder got as far as producing samples.
fn exercise(label: &str, input: &[u8], rng: &mut Rng) -> bool {
    let started = Instant::now();
    let _ = vorbis::is_ogg_vorbis(input);
    let _ = ogg::Pages::new(input, 0, true).count();
    let decoded = vorbis::decode_planar(input).is_ok_and(|d| !d.planes[0].is_empty());
    let _ = vorbis::decode(input, 0, u64::MAX);
    let from = rng.below(40_000) as u64;
    let _ = vorbis::decode(input, from, 5_000);
    assert!(
        started.elapsed() < MAX_CALL_TIME,
        "{label}: took {:?}",
        started.elapsed()
    );
    decoded
}

fn seeds() -> Vec<(String, Vec<u8>)> {
    let mut seeds = Vec::new();
    for (name, seed, channels, floor0, block_sizes) in [
        ("mono", 3u64, 1usize, false, [64, 512]),
        ("coupled", 8, 2, false, [128, 1024]),
        ("surround", 12, 6, false, [64, 256]),
        ("floor0", 14, 2, true, [64, 512]),
    ] {
        let opts = Options {
            channels,
            block_sizes,
            sample_rate: 44100,
            packets: 10,
            packet_bytes: 1500,
            floor0,
            residue_kind: None,
        };
        seeds.push((name.to_owned(), generate(seed, &opts).to_ogg()));
    }
    seeds
}

fn header_length(ogg: &[u8]) -> usize {
    ogg::Pages::new(ogg, 0, false)
        .nth(1)
        .map_or(ogg.len(), |p| p.offset + p.body.len() + 60)
}

fn iterations() -> usize {
    std::env::var("FUZZ_ITERATIONS")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(if cfg!(debug_assertions) {
            2_000
        } else {
            100_000
        })
}

#[test]
fn random_mutations_never_panic_hang_or_over_allocate() {
    let seeds = seeds();
    let per_seed = iterations().div_ceil(seeds.len());
    let (mut total, mut decoded) = (0usize, 0usize);
    for (seed_index, (name, base)) in seeds.iter().enumerate() {
        let mut rng = Rng(
            0x9E37_79B9_7F4A_7C15 ^ (seed_index as u64 + 1).wrapping_mul(0xD1B5_4A32_D192_ED03)
        );
        let header = header_length(base);
        for i in 0..per_seed {
            let input = mutate(&mut rng, base, header);
            decoded += usize::from(exercise(&format!("{name} #{i}"), &input, &mut rng));
            total += 1;
        }
    }
    assert!(
        decoded * 5 >= total,
        "only {decoded} of {total} mutants reached the audio decoder"
    );
    let largest = LARGEST_ALLOCATION.load(Ordering::Relaxed);
    assert!(
        largest <= MAX_ALLOCATION,
        "largest single allocation was {largest} bytes"
    );
}

#[test]
fn truncating_at_every_offset_is_safe() {
    let mut rng = Rng(7);
    for (name, base) in seeds() {
        for cut in (0..base.len().min(4000)).chain((4000..base.len()).step_by(97)) {
            exercise(&format!("{name} cut {cut}"), &base[..cut], &mut rng);
        }
    }
}

#[test]
fn matroska_codec_private_mutations_are_safe() {
    let base = seeds().remove(1).1;
    let pages: Vec<_> = ogg::Pages::new(&base, 0, true).take(2).collect();
    let (ident, rest) = (pages[0].body, pages[1].body);
    let comment_len = u32::from_le_bytes(rest[7..11].try_into().unwrap()) as usize;
    let comment_end = 7 + 4 + comment_len + 4 + 1;
    let (comment, setup) = rest.split_at(comment_end);
    let mut private = vec![2u8];
    for len in [ident.len(), comment.len()] {
        private.extend(std::iter::repeat_n(255u8, len / 255));
        private.push((len % 255) as u8);
    }
    private.extend_from_slice(ident);
    private.extend_from_slice(comment);
    private.extend_from_slice(setup);
    let _ = vorbis::Decoder::from_matroska_private(&private);
    let mut rng = Rng(99);
    for _ in 0..iterations() / 4 {
        let input = mutate(&mut rng, &private, private.len());
        if let Ok(mut decoder) = vorbis::Decoder::from_matroska_private(&input) {
            let mut planes = vec![Vec::new(); decoder.channels()];
            let packet: Vec<u8> = (0..300).map(|_| rng.next() as u8).collect();
            let _ = decoder.decode_packet(&packet, &mut planes);
        }
    }
}
