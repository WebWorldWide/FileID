//! Seeded mutation fuzzing of every demuxer: no panics, bounded time, bounded allocations.

mod common;

use std::alloc::{GlobalAlloc, Layout, System};
use std::io::Cursor;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use common::avi::{self as avi_writer, Frame as AviFrame, Stream};
use common::mp4::{self as mp4_writer, Track};
use fileid_video::demux::{self, Stop};
use fileid_video::io::BoundedReader;

const SEEDS: [&str; 9] = [
    "h264.mp4",
    "h264_frag.mp4",
    "h264.mov",
    "h264.mkv",
    "h264_live.mkv",
    "vp8.webm",
    "mjpeg.avi",
    "h264.ts",
    "hevc.ts",
];
const VIDEO_EXTENSIONS: [&str; 7] = ["mp4", "mov", "mkv", "webm", "avi", "ts", "mpg"];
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
    if let Ok(mut reader) = BoundedReader::new(Cursor::new(input.clone())) {
        let _ = demux::index(&mut reader, Stop::Never);
    }
    if let Ok(sample) = fileid_video::keyframe_near(Cursor::new(input.clone()), 0.25) {
        let _ = fileid_video::decode_keyframe(&sample);
    }
    let _ = fileid_video::probe(Cursor::new(input));
    assert!(
        started.elapsed() < MAX_CALL_TIME,
        "{label}: input took {:?}",
        started.elapsed()
    );
}

fn seed_bytes(name: &str) -> Vec<u8> {
    std::fs::read(common::fixture_dir().join(name)).unwrap_or_else(|e| panic!("{name}: {e}"))
}

fn iterations() -> usize {
    std::env::var("FUZZ_ITERATIONS")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(1500)
}

/// Mutations per fixture: 2000 at `FUZZ_ITERATIONS=100000`, 30 at the default.
fn per_fixture_iterations() -> usize {
    iterations() / 50
}

#[test]
fn random_mutations_never_panic_hang_or_over_allocate() {
    for (seed_index, name) in SEEDS.iter().enumerate() {
        let base = seed_bytes(name);
        let mut rng = Rng(
            0x9E37_79B9_7F4A_7C15 ^ (seed_index as u64 + 1).wrapping_mul(0xD1B5_4A32_D192_ED03)
        );
        for i in 0..iterations() {
            exercise(&format!("{name} #{i}"), mutate(&mut rng, &base));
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
    for name in SEEDS {
        let base = seed_bytes(name);
        let early = 0..base.len().min(2048);
        let later = (2048..base.len()).step_by(97);
        for cut in early.chain(later) {
            exercise(&format!("{name} cut {cut}"), base[..cut].to_vec());
        }
    }
}

#[test]
fn empty_and_tiny_inputs_are_rejected_cleanly() {
    for len in 0..64 {
        exercise("zeros", vec![0; len]);
        exercise("ones", vec![0xFF; len]);
    }
}

fn first_frame(name: &str) -> Vec<u8> {
    let mut reader = common::open(name);
    let index = demux::index(&mut reader, Stop::Never).unwrap();
    demux::read_sample(&mut reader, &index, &index.samples[0]).unwrap()
}

#[test]
fn mjpeg_decoder_survives_mutated_frames() {
    for (seed_index, name) in ["mjpeg.avi", "mjpeg_odd.avi", "mjpeg_stdhuff.avi"]
        .iter()
        .enumerate()
    {
        let base = first_frame(name);
        let mut rng = Rng(0xA076_1D64_78BD_642F ^ (seed_index as u64 + 1));
        for i in 0..iterations() {
            let started = Instant::now();
            let _ = fileid_video::codec::mjpeg::decode_planes(&mutate(&mut rng, &base));
            assert!(
                started.elapsed() < MAX_CALL_TIME,
                "{name} #{i} took {:?}",
                started.elapsed()
            );
        }
    }
    assert!(LARGEST_ALLOCATION.load(Ordering::Relaxed) <= MAX_ALLOCATION);
}

#[test]
fn vp8_header_parsers_survive_mutated_key_frames() {
    use fileid_video::codec::vp8::header::{parse_dimensions, parse_key_frame_header, parse_tag};
    let file = std::fs::File::open(common::fixture_dir().join("vp8.webm")).unwrap();
    let base = fileid_video::keyframe_near(file, 0.25).unwrap().data;
    let mut rng = Rng(0xE703_7ED1_A0B4_28DB);
    for _ in 0..iterations() * 4 {
        let data = mutate(&mut rng, &base);
        let _ = parse_dimensions(&data);
        if let Ok(tag) = parse_tag(&data) {
            let end = (10 + tag.first_partition_size).min(data.len());
            let _ = parse_key_frame_header(data.get(10..end).unwrap_or_default());
        }
    }
}

fn vp8_pixel_seeds() -> Vec<Vec<u8>> {
    let mut seeds = Vec::new();
    let file = std::fs::File::open(common::fixture_dir().join("vp8.webm")).unwrap();
    seeds.push(fileid_video::keyframe_near(file, 0.25).unwrap().data);
    let dir = std::env::var_os("FILEID_VP8_RANDOM")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| {
            std::path::PathBuf::from(std::env::var_os("HOME").unwrap())
                .join("FileIDDev/scratch/lab2-video/vp8random")
        });
    let mut names: Vec<String> = std::fs::read_dir(dir.clone())
        .map(|d| d.filter_map(|e| e.ok()?.file_name().into_string().ok()).collect())
        .unwrap_or_default();
    names.retain(|n| n.ends_with(".ivf"));
    names.sort();
    for name in names.iter().step_by(4) {
        let bytes = std::fs::read(dir.join(name)).unwrap();
        let len = u32::from_le_bytes(bytes[32..36].try_into().unwrap()) as usize;
        seeds.push(bytes[44..44 + len].to_vec());
    }
    seeds
}

/// `FUZZ_ITERATIONS` mutated key frames in total, spread over the seeds, through the full pixel path.
#[test]
fn vp8_pixel_decoder_survives_mutated_key_frames() {
    let seeds = vp8_pixel_seeds();
    let per_seed = iterations().div_ceil(seeds.len()).max(1);
    let (mut decoded, mut rejected) = (0usize, 0usize);
    let mut rng = Rng(0x2545_F491_4F6C_DD1D);
    for (n, base) in seeds.iter().enumerate() {
        for i in 0..per_seed {
            let data = mutate(&mut rng, base);
            let started = Instant::now();
            match fileid_video::codec::vp8::decode_planes(&data) {
                Ok(_) => decoded += 1,
                Err(_) => rejected += 1,
            }
            assert!(
                started.elapsed() < MAX_CALL_TIME,
                "seed {n} #{i}: decode took {:?}",
                started.elapsed()
            );
        }
    }
    eprintln!(
        "vp8 pixel fuzz: {} iterations over {} seeds, {decoded} decoded, {rejected} rejected",
        per_seed * seeds.len(),
        seeds.len()
    );
    assert!(LARGEST_ALLOCATION.load(Ordering::Relaxed) <= MAX_ALLOCATION);
}

#[test]
fn a_tiny_vp8_frame_claiming_the_largest_allowed_size_is_rejected_quickly() {
    let mut frame = vec![0x10, 0x01, 0x00, 0x9D, 0x01, 0x2A];
    frame.extend(8000u16.to_le_bytes());
    frame.extend(8000u16.to_le_bytes());
    frame.extend([0u8; 8]);
    let started = Instant::now();
    let result = fileid_video::codec::vp8::decode_planes(&frame);
    assert!(result.is_err(), "a stream with no macroblock data must not decode");
    assert!(started.elapsed() < MAX_CALL_TIME, "took {:?}", started.elapsed());
    assert!(LARGEST_ALLOCATION.load(Ordering::Relaxed) <= MAX_ALLOCATION);
}

#[test]
fn every_video_fixture_survives_mutation_through_probe_sample_and_decode() {
    let names = common::fixtures_with_extension(&VIDEO_EXTENSIONS);
    for (seed_index, name) in names.iter().enumerate() {
        let base = seed_bytes(name);
        let mut rng = Rng(
            0x6A09_E667_F3BC_C908 ^ (seed_index as u64 + 1).wrapping_mul(0xBB67_AE85_84CA_A73B)
        );
        for i in 0..per_fixture_iterations() {
            exercise(&format!("{name} #{i}"), mutate(&mut rng, &base));
        }
    }
    let largest = LARGEST_ALLOCATION.load(Ordering::Relaxed);
    assert!(
        largest <= MAX_ALLOCATION,
        "largest single allocation was {largest} bytes"
    );
}

fn synthetic_seeds() -> Vec<(&'static str, Vec<u8>)> {
    let mut track = Track::video(6);
    track.edits = vec![(5000, -1), (5000, 0)];
    track.composition = Some(vec![0, 1000, -500, 0, 0, 2000]);
    track.sync = Some(vec![1, 4]);
    let frames: Vec<AviFrame> = (0..6)
        .map(|i| AviFrame::video(vec![i as u8; 40 + i], i % 3 == 0))
        .collect();
    let video = || Stream::video(b"H264", 64, 48);
    vec![
        ("synthetic.mp4", mp4_writer::file(&track)),
        (
            "synthetic_odml.avi",
            avi_writer::opendml_file(&video(), &frames, None),
        ),
        (
            "synthetic_idx1.avi",
            avi_writer::file(&[video()], &frames, true),
        ),
    ]
}

#[test]
fn synthetic_isobmff_and_avi_files_survive_mutation() {
    for (seed_index, (label, base)) in synthetic_seeds().into_iter().enumerate() {
        let mut rng = Rng(0x3C6E_F372_FE94_F82B ^ (seed_index as u64 + 1));
        for i in 0..iterations() {
            exercise(&format!("{label} #{i}"), mutate(&mut rng, &base));
        }
    }
    assert!(LARGEST_ALLOCATION.load(Ordering::Relaxed) <= MAX_ALLOCATION);
}
