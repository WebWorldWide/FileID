//! The fragmented-MP4 sample reader against ffprobe's packet list, and mutation fuzzing of it.

use std::alloc::{GlobalAlloc, Layout, System};
use std::io::Cursor;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use fileid_video::demux::isobmff::fragments::{Fragmented, is_fragmented, scan};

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

const CLIPS: [(&str, &[&str], &str); 6] = [
    (
        "frag_every_frame_separate.mp4",
        &["-c:v", "h264", "-bf", "2", "-g", "15", "-c:a", "aac"],
        "frag_every_frame+empty_moov+default_base_moof+separate_moof",
    ),
    (
        "frag_moof_base.mp4",
        &["-c:v", "h264", "-bf", "2", "-g", "15", "-c:a", "aac"],
        "frag_keyframe+empty_moov+default_base_moof",
    ),
    (
        "frag_data_offset.mp4",
        &["-c:v", "h264", "-bf", "2", "-g", "15", "-c:a", "aac"],
        "frag_keyframe+empty_moov",
    ),
    (
        "frag_every_frame.mp4",
        &["-c:v", "h264", "-g", "15", "-c:a", "aac"],
        "frag_every_frame+empty_moov+default_base_moof",
    ),
    (
        "frag_separate_moof.mp4",
        &["-c:v", "h264", "-bf", "2", "-g", "15", "-c:a", "libopus"],
        "frag_keyframe+empty_moov+default_base_moof+separate_moof",
    ),
    (
        "frag_vp9.mp4",
        &[
            "-c:v",
            "libvpx-vp9",
            "-g",
            "15",
            "-b:v",
            "200k",
            "-c:a",
            "aac",
        ],
        "frag_keyframe+empty_moov+default_base_moof",
    ),
];

fn fixtures() -> &'static PathBuf {
    static DIR: OnceLock<PathBuf> = OnceLock::new();
    DIR.get_or_init(|| {
        let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("fragment-fixtures");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        for (name, codecs, flags) in CLIPS {
            let status = Command::new("ffmpeg")
                .args([
                    "-v",
                    "error",
                    "-y",
                    "-f",
                    "lavfi",
                    "-i",
                    "testsrc2=size=160x96:rate=15:duration=3",
                ])
                .args([
                    "-f",
                    "lavfi",
                    "-i",
                    "sine=frequency=440:sample_rate=48000:duration=3",
                ])
                .args(codecs)
                .args(["-pix_fmt", "yuv420p", "-shortest", "-movflags", flags])
                .arg(dir.join(name))
                .status()
                .unwrap_or_else(|e| panic!("ffmpeg is needed to make test clips: {e}"));
            assert!(status.success(), "ffmpeg could not make {name}");
        }
        dir
    })
}

struct Packet {
    stream: u32,
    pos: u64,
    size: u32,
    key: bool,
    dts: i64,
    duration: Option<i64>,
}

fn ffprobe_packets(path: &Path) -> Vec<Packet> {
    let out = Command::new("ffprobe")
        .args([
            "-v",
            "error",
            "-show_entries",
            "packet=stream_index,pos,size,flags,dts,duration",
            "-of",
            "csv=p=0",
        ])
        .arg(path)
        .output()
        .expect("ffprobe");
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .map(|line| {
            let f: Vec<&str> = line.split(',').collect();
            Packet {
                stream: f[0].parse().unwrap(),
                dts: f[1].parse().unwrap(),
                duration: f[2].parse().ok(),
                size: f[3].parse().unwrap(),
                pos: f[4].parse().unwrap(),
                key: f[5].starts_with('K'),
            }
        })
        .collect()
}

fn read(path: &Path) -> Fragmented {
    scan(std::fs::File::open(path).unwrap(), &AtomicBool::new(false)).unwrap()
}

#[test]
fn every_fragment_layout_matches_the_packets_ffprobe_finds() {
    for (name, _, _) in CLIPS {
        let path = fixtures().join(name);
        assert!(
            is_fragmented(std::fs::File::open(&path).unwrap()).unwrap(),
            "{name}"
        );
        let ours = read(&path);
        let theirs = ffprobe_packets(&path);
        assert_eq!(ours.samples.len(), theirs.len(), "{name}: sample count");
        let ids: Vec<u32> = {
            let mut ids: Vec<u32> = ours.samples.iter().map(|s| s.track_id).collect();
            ids.dedup();
            ids.sort_unstable();
            ids.dedup();
            ids
        };
        assert_eq!(ids.len(), 2, "{name}: both tracks present");
        for (stream, id) in ids.iter().enumerate() {
            let mine: Vec<_> = ours.samples.iter().filter(|s| s.track_id == *id).collect();
            let other: Vec<_> = theirs
                .iter()
                .filter(|p| p.stream as usize == stream)
                .collect();
            assert_eq!(mine.len(), other.len(), "{name}: track {id}");
            for (i, (a, b)) in mine.iter().zip(&other).enumerate() {
                assert_eq!(
                    (a.offset, a.size, a.sync),
                    (b.pos, b.size, b.key),
                    "{name}: track {id}"
                );
                assert_eq!(
                    a.dts,
                    b.dts + mine[0].dts - other[0].dts,
                    "{name}: decode time"
                );
                let expected = mine
                    .get(i + 1)
                    .map_or(b.duration.unwrap_or(i64::from(a.duration)), |next| {
                        next.dts - a.dts
                    });
                assert_eq!(
                    i64::from(a.duration),
                    expected,
                    "{name}: duration of sample {i}"
                );
            }
        }
    }
}

#[test]
fn a_file_with_a_plain_movie_box_is_not_fragmented() {
    let plain = fixtures().join("plain.mp4");
    let status = Command::new("ffmpeg")
        .args([
            "-v",
            "error",
            "-y",
            "-f",
            "lavfi",
            "-i",
            "testsrc2=size=64x48:rate=10:duration=1",
            "-c:v",
            "h264",
        ])
        .arg(&plain)
        .status()
        .unwrap();
    assert!(status.success());
    assert!(!is_fragmented(std::fs::File::open(&plain).unwrap()).unwrap());
}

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
    match rng.below(6) {
        0 => {
            for _ in 0..=rng.below(8) {
                let at = rng.below(data.len());
                data[at] ^= 1 + rng.below(255) as u8;
            }
        }
        1 => data.truncate(rng.below(data.len())),
        2..=4 => {
            let width = if rng.below(2) == 0 { 4 } else { 8 };
            let at = rng.below(data.len());
            overwrite(&mut data, at, SPECIAL[rng.below(SPECIAL.len())], width);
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

fn exercise(label: &str, input: Vec<u8>) -> bool {
    let started = Instant::now();
    let length = input.len() as u64;
    let fragmented = is_fragmented(Cursor::new(&input[..]));
    let accepted = scan(Cursor::new(input), &AtomicBool::new(false));
    let parsed = accepted.is_ok();
    if let Ok(file) = accepted {
        assert!(
            fragmented.is_ok(),
            "{label}: scan succeeded where is_fragmented failed"
        );
        for s in &file.samples {
            assert!(
                s.offset + u64::from(s.size) <= length,
                "{label}: sample outside the file"
            );
            assert!(s.size > 0, "{label}: empty sample");
        }
    }
    assert!(
        started.elapsed() < MAX_CALL_TIME,
        "{label}: took {:?}",
        started.elapsed()
    );
    parsed
}

fn iterations() -> usize {
    std::env::var("FUZZ_ITERATIONS")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(1500)
}

#[test]
fn random_mutations_of_fragmented_files_never_panic_hang_or_over_allocate() {
    let (mut accepted, mut total) = (0usize, 0usize);
    for (seed_index, (name, _, _)) in CLIPS.iter().enumerate() {
        let base = std::fs::read(fixtures().join(name)).unwrap();
        let mut rng = Rng(
            0x9E37_79B9_7F4A_7C15 ^ (seed_index as u64 + 1).wrapping_mul(0xD1B5_4A32_D192_ED03)
        );
        for i in 0..iterations() {
            accepted += usize::from(exercise(&format!("{name} #{i}"), mutate(&mut rng, &base)));
            total += 1;
        }
    }
    assert!(
        accepted * 10 > total && accepted < total,
        "the mutants should reach the parser, not stop at the first box: {accepted} of {total} parsed"
    );
    let largest = LARGEST_ALLOCATION.load(Ordering::Relaxed);
    assert!(
        largest <= MAX_ALLOCATION,
        "largest single allocation was {largest} bytes"
    );
}

#[test]
fn truncating_a_fragmented_file_at_every_early_offset_and_a_stride_beyond_is_safe() {
    for (name, _, _) in CLIPS {
        let base = std::fs::read(fixtures().join(name)).unwrap();
        let early = 0..base.len().min(2048);
        let later = (2048..base.len()).step_by(97);
        for cut in early.chain(later) {
            exercise(&format!("{name} cut {cut}"), base[..cut].to_vec());
        }
    }
}

fn boxed(kind: &[u8; 4], body: &[u8]) -> Vec<u8> {
    let mut out = ((body.len() + 8) as u32).to_be_bytes().to_vec();
    out.extend_from_slice(kind);
    out.extend_from_slice(body);
    out
}

#[test]
fn a_huge_sample_count_with_default_sizes_is_bounded_by_the_file_and_the_sample_limit() {
    for count in [u32::MAX, 20_000_000] {
        huge_count(count);
    }
}

fn huge_count(count: u32) {
    let mut trex = vec![0u8; 4];
    trex.extend_from_slice(&1u32.to_be_bytes());
    trex.extend_from_slice(&[0, 0, 0, 1, 0, 0, 0, 1, 0, 0, 0, 1, 0, 0, 0, 0]);
    let moov = boxed(b"moov", &boxed(b"mvex", &boxed(b"trex", &trex)));
    let mut tfhd = vec![0, 0x02, 0, 0];
    tfhd.extend_from_slice(&1u32.to_be_bytes());
    let mut trun = vec![0, 0, 0, 0];
    trun.extend_from_slice(&count.to_be_bytes());
    let moof = boxed(
        b"moof",
        &boxed(
            b"traf",
            &[boxed(b"tfhd", &tfhd), boxed(b"trun", &trun)].concat(),
        ),
    );
    let mut file = boxed(b"ftyp", b"isom\0\0\0\0isom");
    file.extend(moov);
    file.extend(moof);
    file.extend(boxed(b"mdat", &vec![0u8; 8 << 20]));
    let started = Instant::now();
    let result = scan(Cursor::new(file), &AtomicBool::new(false));
    assert!(
        result.is_err(),
        "four billion samples cannot come from an 8 MiB file"
    );
    assert!(started.elapsed() < MAX_CALL_TIME);
    assert!(LARGEST_ALLOCATION.load(Ordering::Relaxed) <= MAX_ALLOCATION);
}
