//! Seeded mutation fuzzing of the whole-file Matroska reader against files our own writer produced: no panics, bounded
//! time, bounded allocations, and no packet that points outside the file.

mod common;

use std::alloc::{GlobalAlloc, Layout, System};
use std::io::Cursor;
use std::sync::atomic::AtomicBool;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use fileid_video::demux::matroska::streams::scan;
use fileid_video::mux::matroska::{DocType, MatroskaWriter, Packet, TrackSpec};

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
    let length = input.len() as u64;
    if let Ok(file) = scan(Cursor::new(input), &AtomicBool::new(false)) {
        for p in &file.packets {
            assert!(
                p.offset + u64::from(p.size) <= length,
                "{label}: packet outside the file"
            );
        }
    }
    assert!(
        started.elapsed() < MAX_CALL_TIME,
        "{label}: took {:?}",
        started.elapsed()
    );
}

fn synthetic(doc: DocType, with_groups: bool) -> Vec<u8> {
    let mut video = TrackSpec::video(1, "V_VP9", vec![1, 2, 3], 64, 48);
    video.default_duration_ns = 33_000_000;
    video.roll_degrees = -90.0;
    let audio = TrackSpec::audio(2, "A_OPUS", vec![9; 19], 48000.0, 2);
    let mut subtitle = TrackSpec::video(3, "S_TEXT/UTF8", vec![], 1, 1);
    subtitle.kind = fileid_video::mux::matroska::Kind::Subtitle;
    let tracks = if with_groups {
        vec![video, audio, subtitle]
    } else {
        vec![video, audio]
    };
    let mut writer = MatroskaWriter::new(Cursor::new(Vec::new()), doc, tracks, "fuzz").unwrap();
    for i in 0..90i64 {
        let data = vec![i as u8; 30 + (i % 7) as usize];
        let pts = i * 33_000_000;
        writer
            .write_packet(Packet {
                track: 1,
                pts_ns: pts,
                duration_ns: None,
                key: i % 30 == 0,
                data: &data,
            })
            .unwrap();
        writer
            .write_packet(Packet {
                track: 2,
                pts_ns: pts,
                duration_ns: Some(20_000_000),
                key: true,
                data: &data[..20],
            })
            .unwrap();
        if with_groups && i % 10 == 0 {
            writer
                .write_packet(Packet {
                    track: 3,
                    pts_ns: pts,
                    duration_ns: Some(500_000_000),
                    key: true,
                    data: b"hello",
                })
                .unwrap();
        }
    }
    writer.finish(Some(3_000_000_000)).unwrap().into_inner()
}

fn seeds() -> Vec<(String, Vec<u8>)> {
    let mut seeds = vec![
        ("webm".to_owned(), synthetic(DocType::WebM, false)),
        (
            "mkv with block groups".to_owned(),
            synthetic(DocType::Matroska, true),
        ),
    ];
    for name in common::mux::clip_names() {
        let bytes = std::fs::read(common::mux::mux_fixture_dir().join(name)).unwrap();
        seeds.push((name.to_owned(), bytes));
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
fn random_mutations_of_our_own_output_never_panic_hang_or_over_allocate() {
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
fn truncating_at_every_early_offset_and_a_stride_beyond_is_safe() {
    for (name, base) in seeds() {
        let early = 0..base.len().min(2048);
        let later = (2048..base.len()).step_by(97);
        for cut in early.chain(later) {
            exercise(&format!("{name} cut {cut}"), base[..cut].to_vec());
        }
    }
}
