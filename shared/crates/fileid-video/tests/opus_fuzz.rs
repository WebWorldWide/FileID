//! Seeded mutation fuzzing of the Opus decoder: no panics, bounded time, bounded allocations, finite output.
//!
//! Seeds are real packets from every mode, bandwidth, frame size, channel count and packet layout libopus writes.
//! A mutant is one corrupted packet decoded with the packets before it as state.

mod common;

use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use common::opus::make;
use fileid_video::audio::opus::Decoder;
use fileid_video::audio::opus::stream::{decode, read_ogg};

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
    match rng.below(8) {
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
        4 => data[0] = rng.next() as u8,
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
        _ => {
            let flags = rng.next() as u8;
            data[0] = (data[0] & !3) | 3;
            if data.len() > 1 {
                data[1] = flags;
            }
            for _ in 0..rng.below(4) {
                let at = rng.below(data.len());
                data[at] = rng.next() as u8;
            }
        }
    }
    data
}

struct Stream {
    name: String,
    channels: usize,
    packets: Vec<Vec<u8>>,
}

fn seeds() -> Vec<Stream> {
    let clips: [(&str, &str, u32, &[&str]); 12] = [
        (
            "silk-nb",
            "speech",
            1,
            &["-b:a", "8k", "-application", "voip", "-cutoff", "4000"],
        ),
        (
            "silk-mb",
            "speech",
            1,
            &["-b:a", "10k", "-application", "voip", "-cutoff", "6000"],
        ),
        (
            "silk-wb",
            "speech",
            1,
            &["-b:a", "20k", "-application", "voip"],
        ),
        (
            "silk-stereo",
            "speech",
            2,
            &["-b:a", "28k", "-application", "voip"],
        ),
        (
            "hybrid",
            "speech",
            1,
            &["-b:a", "32k", "-application", "audio"],
        ),
        (
            "hybrid-stereo",
            "mixed",
            2,
            &["-b:a", "40k", "-application", "audio"],
        ),
        (
            "celt-mono",
            "music",
            1,
            &["-b:a", "64k", "-application", "lowdelay"],
        ),
        (
            "celt-stereo",
            "music",
            2,
            &["-b:a", "128k", "-application", "audio"],
        ),
        (
            "celt-2.5ms",
            "music",
            2,
            &[
                "-b:a",
                "96k",
                "-application",
                "lowdelay",
                "-frame_duration",
                "2.5",
            ],
        ),
        (
            "fec",
            "speech",
            1,
            &[
                "-b:a",
                "24k",
                "-application",
                "voip",
                "-packet_loss",
                "25",
                "-fec",
                "1",
            ],
        ),
        (
            "multi-frame",
            "mixed",
            1,
            &["-b:a", "16k", "-frame_duration", "120"],
        ),
        (
            "switching",
            "mixed",
            2,
            &["-b:a", "24k", "-application", "audio"],
        ),
    ];
    clips
        .iter()
        .map(|(name, kind, channels, args)| {
            let path = make(&format!("fuzz-{name}.opus"), kind, *channels, 3.0, args);
            let ogg = read_ogg(&std::fs::read(path).unwrap()).unwrap();
            Stream {
                name: (*name).to_owned(),
                channels: *channels as usize,
                packets: ogg.packets,
            }
        })
        .collect()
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

fn decode_checked(label: &str, decoder: &mut Decoder, packet: &[u8]) {
    let started = Instant::now();
    let mut out = Vec::new();
    let _ = decoder.decode(packet, &mut out);
    assert!(
        started.elapsed() < MAX_CALL_TIME,
        "{label}: took {:?}",
        started.elapsed()
    );
    assert!(out.len() <= 5760 * 2, "{label}: {} samples", out.len());
    assert!(
        out.iter().all(|v| v.is_finite()),
        "{label}: non-finite output"
    );
}

#[test]
fn corrupted_packets_never_panic_hang_or_over_allocate() {
    let streams = seeds();
    let total = mutants();
    let mut rng = Rng(0x9E37_79B9_7F4A_7C15);
    let mut decoded = 0;
    let mut iteration = 0;
    while decoded < total {
        let stream = &streams[rng.below(streams.len())];
        let donor = &streams[rng.below(streams.len())].packets;
        let channels = if rng.below(8) == 0 {
            3 - stream.channels
        } else {
            stream.channels
        };
        let mut decoder = Decoder::new(channels).unwrap();
        let first = rng.below(stream.packets.len());
        let warm_from = first.saturating_sub(rng.below(3));
        for packet in &stream.packets[warm_from..first] {
            decode_checked("warm-up", &mut decoder, packet);
        }
        let run = 1 + rng.below(4);
        for k in 0..run {
            let base = &stream.packets[(first + k) % stream.packets.len()];
            let donor_packet = &donor[rng.below(donor.len())];
            let packet = mutate(&mut rng, base, donor_packet);
            if packet.is_empty() {
                continue;
            }
            decode_checked(
                &format!("{} #{iteration}.{k}", stream.name),
                &mut decoder,
                &packet,
            );
            decoded += 1;
        }
        iteration += 1;
    }
    let largest = LARGEST_ALLOCATION.load(Ordering::Relaxed);
    assert!(
        largest <= MAX_ALLOCATION,
        "largest single allocation was {largest} bytes"
    );
}

#[test]
fn random_bytes_as_packets_are_safe() {
    let mut rng = Rng(0xD1B5_4A32_D192_ED03);
    for i in 0..mutants() / 10 {
        let mut decoder = Decoder::new(1 + rng.below(2)).unwrap();
        let len = 1 + rng.below(300);
        let packet: Vec<u8> = (0..len).map(|_| rng.next() as u8).collect();
        decode_checked(&format!("random #{i}"), &mut decoder, &packet);
    }
}

#[test]
fn corrupted_ogg_files_are_safe_to_read_and_decode() {
    let path = make("fuzz-ogg.opus", "mixed", 2, 2.0, &["-b:a", "24k"]);
    let base = std::fs::read(path).unwrap();
    let mut rng = Rng(0xA076_1D64_78BD_642F);
    for i in 0..mutants() / 20 {
        let mut data = base.clone();
        for _ in 0..=rng.below(6) {
            match rng.below(3) {
                0 => {
                    let at = rng.below(data.len());
                    data[at] ^= 1 << rng.below(8);
                }
                1 => data.truncate(rng.below(data.len() + 1)),
                _ => {
                    let at = rng.below(data.len());
                    data[at] = rng.next() as u8;
                }
            }
            if data.is_empty() {
                data.push(0);
            }
        }
        let started = Instant::now();
        if let Ok(ogg) = read_ogg(&data) {
            let _ = decode(
                &ogg.head,
                ogg.packets.iter().map(Vec::as_slice),
                ogg.total_samples,
            );
        }
        assert!(
            started.elapsed() < Duration::from_secs(10),
            "ogg #{i}: took {:?}",
            started.elapsed()
        );
    }
    let largest = LARGEST_ALLOCATION.load(Ordering::Relaxed);
    assert!(
        largest <= MAX_ALLOCATION.max(base.len() * 4),
        "largest single allocation was {largest} bytes"
    );
}
