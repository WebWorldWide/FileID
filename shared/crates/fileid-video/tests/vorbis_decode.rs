//! The Vorbis decoder against ffmpeg's decoder: files ffmpeg encodes, streams with random but valid setup headers
//! (floors 0 and 1, residues 0 to 2, coupling, submaps, every block size, 1 to 8 channels) and, when a list of
//! libvorbis-encoded files is given in `VORBIS_CORPUS`, those too.

mod common;

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::AtomicBool;

use common::vorbis_gen::{Options, generate};
use fileid_video::audio::{ogg, vorbis};
use fileid_video::demux::matroska::streams::{TrackKind, scan};

fn scratch() -> PathBuf {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("vorbis-decode");
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn ffmpeg_floats(path: &Path) -> Vec<f32> {
    let out = Command::new("ffmpeg")
        .args(["-v", "error", "-cpuflags", "0", "-i"])
        .arg(path)
        .args(["-f", "f32le", "-acodec", "pcm_f32le", "-"])
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "ffmpeg could not decode {}: {}",
        path.display(),
        String::from_utf8_lossy(&out.stderr)
    );
    out.stdout
        .as_chunks::<4>()
        .0
        .iter()
        .map(|b| f32::from_le_bytes(*b))
        .collect()
}

/// ffmpeg's channel order for a Vorbis stream of `channels` channels: entry `j` is the Vorbis channel it outputs
/// at position `j`.
fn ffmpeg_order(channels: usize) -> Vec<usize> {
    match channels {
        3 => vec![0, 2, 1],
        5 => vec![0, 2, 1, 3, 4],
        6 => vec![0, 2, 1, 5, 3, 4],
        7 => vec![0, 2, 1, 6, 5, 3, 4],
        8 => vec![0, 2, 1, 7, 5, 6, 3, 4],
        n => (0..n).collect(),
    }
}

struct Comparison {
    frames: usize,
    peak: f32,
    worst: f32,
}

fn compare(planes: &[Vec<f32>], reference: &[f32]) -> Comparison {
    let channels = planes.len();
    let order = ffmpeg_order(channels);
    let frames = planes[0].len().min(reference.len() / channels);
    let (mut peak, mut worst) = (0f32, 0f32);
    for i in 0..frames {
        for (j, &v) in order.iter().enumerate() {
            let expected = reference[i * channels + j];
            peak = peak.max(expected.abs());
            worst = worst.max((planes[v][i] - expected).abs());
        }
    }
    Comparison {
        frames,
        peak,
        worst,
    }
}

fn assert_close(label: &str, c: &Comparison) {
    let allowed = 1e-4f32.max(4e-7 * c.peak);
    assert!(
        c.worst <= allowed,
        "{label}: worst error {} over {} frames, peak {}",
        c.worst,
        c.frames,
        c.peak
    );
}

fn encode(name: &str, seconds: f64, args: &[&str]) -> PathBuf {
    let path = scratch().join(name);
    let source = format!(
        "aevalsrc=0.4*sin(2*PI*440*t)+0.2*sin(2*PI*3100*t)+0.25*(random(0)-0.5)|0.3*sin(2*PI*660*t)+0.25*(random(1)-0.5):s=44100:d={seconds}:c=stereo"
    );
    let status = Command::new("ffmpeg")
        .args([
            "-v", "error", "-y", "-f", "lavfi", "-i", &source, "-c:a", "vorbis", "-strict", "-2",
        ])
        .args(args)
        .arg(&path)
        .status()
        .expect("ffmpeg");
    assert!(status.success(), "ffmpeg could not encode {name}");
    path
}

#[test]
fn an_ogg_file_ffmpeg_encodes_decodes_like_ffmpeg() {
    let path = encode("stereo.ogg", 3.0, &[]);
    let data = std::fs::read(&path).unwrap();
    assert!(vorbis::is_ogg_vorbis(&data));
    let decoded = vorbis::decode_planar(&data).unwrap();
    assert_eq!((decoded.planes.len(), decoded.sample_rate), (2, 44100));
    let comparison = compare(&decoded.planes, &ffmpeg_floats(&path));
    assert!(
        comparison.frames >= 44100 * 3 - 4096,
        "{} frames",
        comparison.frames
    );
    assert_close("stereo.ogg", &comparison);
}

#[test]
fn every_ffmpeg_quality_setting_decodes_like_ffmpeg() {
    for q in ["-1", "2", "5", "10"] {
        let name = format!("q{q}.ogg");
        let path = encode(&name, 2.0, &["-q:a", q]);
        let decoded = vorbis::decode_planar(&std::fs::read(&path).unwrap()).unwrap();
        assert_close(&name, &compare(&decoded.planes, &ffmpeg_floats(&path)));
    }
}

#[test]
fn vorbis_in_matroska_and_webm_decodes_packet_by_packet() {
    for name in ["tracks.mkv", "tracks.webm"] {
        let path = encode(name, 3.0, &[]);
        let file = scan(std::fs::File::open(&path).unwrap(), &AtomicBool::new(false)).unwrap();
        let track = file
            .tracks
            .iter()
            .find(|t| t.kind == TrackKind::Audio)
            .unwrap();
        assert_eq!(track.codec_id, "A_VORBIS");
        let mut decoder = vorbis::Decoder::from_matroska_private(&track.codec_private).unwrap();
        assert_eq!((decoder.channels(), decoder.sample_rate()), (2, 44100));
        let bytes = std::fs::read(&path).unwrap();
        let mut planes = vec![Vec::new(), Vec::new()];
        for packet in file.packets.iter().filter(|p| p.track == track.number) {
            let at = packet.offset as usize;
            decoder
                .decode_packet(&bytes[at..at + packet.size as usize], &mut planes)
                .unwrap();
        }
        let comparison = compare(&planes, &ffmpeg_floats(&path));
        assert!(
            comparison.frames >= 44100 * 3 - 4096,
            "{name}: {} frames",
            comparison.frames
        );
        assert_close(name, &comparison);
    }
}

#[test]
fn windows_of_a_long_file_equal_the_same_samples_of_a_full_decode() {
    let path = encode("long.ogg", 12.0, &["-page_duration", "100000"]);
    let data = std::fs::read(&path).unwrap();
    let pages = ogg::Pages::new(&data, 0, true).count();
    assert!(pages > 60, "{pages} pages");
    let full = vorbis::decode(&data, 0, u64::MAX).unwrap();
    assert_eq!(full.channels, 2);
    assert!(full.samples.len() >= 2 * 44100 * 12 - 8192);
    for (from, count) in [
        (0u64, 1000u64),
        (1, 1),
        (44_100, 22_050),
        (300_000, 4_096),
        (500_000, 100_000),
        (528_000, 1_000_000),
    ] {
        let window = vorbis::decode(&data, from, count).unwrap();
        let start = (from as usize * 2).min(full.samples.len());
        let end = ((from + count) as usize * 2).min(full.samples.len());
        assert_eq!(
            window.samples,
            full.samples[start..end],
            "window {from}+{count}"
        );
    }
}

#[test]
fn files_made_by_libvorbis_decode_like_ffmpeg_when_a_corpus_is_listed() {
    let Some(list) = std::env::var_os("VORBIS_CORPUS") else {
        return;
    };
    let mut checked = 0;
    for line in std::fs::read_to_string(list).unwrap().lines() {
        let path = Path::new(line);
        let data = std::fs::read(path).unwrap();
        let decoded = vorbis::decode_planar(&data).unwrap_or_else(|e| panic!("{line}: {e}"));
        let comparison = compare(&decoded.planes, &ffmpeg_floats(path));
        assert_close(line, &comparison);
        checked += 1;
    }
    assert!(checked > 0);
}

fn random_stream_options(seed: u64) -> Options {
    let sizes = [
        [64, 512],
        [256, 2048],
        [128, 1024],
        [512, 8192],
        [256, 256],
        [1024, 2048],
    ];
    let channel_counts = [1, 2, 3, 4, 5, 6, 8];
    let channels = std::env::var("CHANNELS")
        .map_or(channel_counts[seed as usize % channel_counts.len()], |v| {
            v.parse().unwrap()
        });
    let block_sizes = sizes[(seed as usize / 3) % sizes.len()];
    Options {
        channels,
        block_sizes,
        sample_rate: [44100, 48000, 22050][seed as usize % 3],
        packets: 24,
        packet_bytes: (block_sizes[1] / 2 * channels * 3).max(12_000),
        floor0: seed % 5 == 4,
        residue_kind: if seed % 7 < 3 { Some(seed % 7) } else { None },
    }
}

#[test]
fn random_valid_setups_decode_like_ffmpeg() {
    let count: u64 = std::env::var("SEEDS").map_or(35, |v| v.parse().unwrap());
    let mut floor0_checked = 0;
    for seed in 0..count {
        let opts = random_stream_options(seed);
        let ogg = generate(seed, &opts).to_ogg();
        let path = scratch().join(format!("random-{seed}.ogg"));
        std::fs::write(&path, &ogg).unwrap();
        let decoded = vorbis::decode_planar(&ogg).unwrap_or_else(|e| panic!("seed {seed}: {e}"));
        let comparison = compare(&decoded.planes, &ffmpeg_floats(&path));
        assert_eq!(
            comparison.frames,
            decoded.planes[0].len(),
            "seed {seed}: ffmpeg decoded a different length"
        );
        let label = format!(
            "seed {seed} ({} channels, blocks {:?}, floor0 {})",
            opts.channels, opts.block_sizes, opts.floor0
        );
        if opts.floor0 {
            // ffmpeg evaluates floor 0 in single precision, which costs a few parts in 10,000 when the curve is steep.
            assert!(
                comparison.worst <= 3e-3 * comparison.peak.max(1.0),
                "{label}: {} against peak {}",
                comparison.worst,
                comparison.peak
            );
            floor0_checked += 1;
        } else {
            assert_close(&label, &comparison);
        }
    }
    assert!(floor0_checked > 0 || count < 5);
}
