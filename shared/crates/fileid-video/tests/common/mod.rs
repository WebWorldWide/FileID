#![allow(dead_code)]

pub mod avi;
pub mod jpeg;
pub mod mp3_gen;
pub mod mp4;
pub mod mpeg12_gen;
pub mod mux;
pub mod opus;
pub mod vorbis_gen;

use std::collections::HashMap;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::PathBuf;

use fileid_video::{Codec, Index};

/// A fixture directory named by `var`, or one generated once by `script` (which needs ffmpeg) under the
/// target directory and reused by later runs.
fn generated_dir(var: &str, name: &str, script: &str, extra: &[PathBuf]) -> PathBuf {
    static GENERATING: std::sync::Mutex<()> = std::sync::Mutex::new(());
    if let Some(dir) = std::env::var_os(var) {
        return PathBuf::from(dir);
    }
    let _guard = GENERATING.lock().unwrap_or_else(|e| e.into_inner());
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(name);
    if dir.join(".complete").exists() {
        return dir;
    }
    let tests = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests");
    let partial = dir.with_extension("partial");
    let _ = std::fs::remove_dir_all(&partial);
    let status = std::process::Command::new("python3")
        .current_dir(&tests)
        .args(["-I", script])
        .arg(&partial)
        .args(extra)
        .status()
        .unwrap_or_else(|e| {
            panic!("cannot run python3 for fixtures (set {var} to a prepared directory): {e}")
        });
    assert!(
        status.success(),
        "{} failed; it needs ffmpeg and ffprobe with libx264, libx265 and libvpx",
        script
    );
    std::fs::write(partial.join(".complete"), b"").unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::rename(&partial, &dir).unwrap();
    dir
}

pub fn fixture_dir() -> PathBuf {
    generated_dir(
        "FILEID_VIDEO_FIXTURES",
        "video-fixtures",
        "make_fixtures.py",
        &[],
    )
}

pub fn vp8_fixture_dir() -> PathBuf {
    generated_dir(
        "FILEID_VP8_FIXTURES",
        "vp8-fixtures",
        "make_vp8_fixtures.py",
        &[],
    )
}

pub fn vp9_fixture_dir() -> PathBuf {
    generated_dir(
        "FILEID_VP9_FIXTURES",
        "vp9-fixtures",
        "make_vp9_fixtures.py",
        &[],
    )
}

pub fn vp9_mutant_dir() -> PathBuf {
    generated_dir(
        "FILEID_VP9_MUTANTS",
        "vp9-mutants",
        "make_vp9_mutants.py",
        &[vp9_fixture_dir()],
    )
}

pub fn vp8_inter_dir() -> PathBuf {
    generated_dir("FILEID_VP8_INTER", "vp8-inter", "make_vp8_inter.py", &[])
}

pub fn vp8_random_dir() -> PathBuf {
    generated_dir("FILEID_VP8_RANDOM", "vp8-random", "make_vp8_random.py", &[])
}

pub fn fixtures_with_extension(exts: &[&str]) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(fixture_dir())
        .expect("fixture dir missing: run tests/make_fixtures.sh")
        .filter_map(|e| e.ok()?.file_name().into_string().ok())
        .filter(|n| exts.iter().any(|x| n.ends_with(&format!(".{x}"))))
        .collect();
    names.sort();
    assert!(!names.is_empty(), "no fixtures for {exts:?}");
    names
}

const FIXTURE_FPS: f64 = 15.0;

pub struct Reference {
    pub codec_name: String,
    pub width: u32,
    pub height: u32,
    pub duration_s: f64,
    pub packets: Vec<RefPacket>,
}

pub struct RefPacket {
    pub pts_s: f64,
    pub size: u32,
    pub key: bool,
    pub crc: u32,
}

pub fn reference(name: &str) -> Reference {
    let dir = fixture_dir();
    let probe = std::fs::read_to_string(dir.join(format!("{name}.probe"))).unwrap();
    let kv: HashMap<&str, &str> = probe.lines().filter_map(|l| l.split_once('=')).collect();
    let packets = std::fs::read_to_string(dir.join(format!("{name}.packets"))).unwrap();
    let packets = packets
        .lines()
        .enumerate()
        .map(|(ordinal, line)| {
            let f: HashMap<&str, &str> =
                line.split('|').filter_map(|p| p.split_once('=')).collect();
            RefPacket {
                pts_s: f["pts_time"]
                    .parse()
                    .unwrap_or(ordinal as f64 / FIXTURE_FPS),
                size: f["size"].parse().unwrap(),
                key: f["flags"].starts_with('K'),
                crc: u32::from_str_radix(f["data_hash"].trim_start_matches("CRC32:"), 16).unwrap(),
            }
        })
        .collect();
    Reference {
        codec_name: kv["codec_name"].to_string(),
        width: kv["width"].parse().unwrap(),
        height: kv["height"].parse().unwrap(),
        duration_s: kv["duration"]
            .parse()
            .or_else(|_| kv["format_duration"].parse())
            .unwrap_or(0.0),
        packets,
    }
}

pub fn crc32(data: &[u8]) -> u32 {
    let mut crc = !0u32;
    for &b in data {
        crc ^= u32::from(b);
        for _ in 0..8 {
            crc = if crc & 1 != 0 {
                (crc >> 1) ^ 0xEDB8_8320
            } else {
                crc >> 1
            };
        }
    }
    !crc
}

pub fn codec_name(c: Codec) -> &'static str {
    match c {
        Codec::H264 => "h264",
        Codec::Hevc => "hevc",
        Codec::Vp8 => "vp8",
        Codec::Vp9 => "vp9",
        Codec::Av1 => "av1",
        Codec::Mjpeg => "mjpeg",
        Codec::Mpeg4 => "mpeg4",
        Codec::Other(tag) if &tag == b"MPEG" => "mpeg2video",
        Codec::Other(_) => "other",
    }
}

pub fn read_bytes(name: &str, offset: u64, size: u32) -> Vec<u8> {
    let mut f = File::open(fixture_dir().join(name)).unwrap();
    f.seek(SeekFrom::Start(offset)).unwrap();
    let mut buf = vec![0; size as usize];
    f.read_exact(&mut buf).unwrap();
    buf
}

pub fn open(name: &str) -> fileid_video::io::BoundedReader<File> {
    fileid_video::io::BoundedReader::new(File::open(fixture_dir().join(name)).unwrap()).unwrap()
}

pub fn assert_matches_ffprobe(name: &str, index: &Index) {
    let want = reference(name);
    assert_eq!(
        codec_name(index.track.codec),
        want.codec_name,
        "{name} codec"
    );
    let (w, h) = (index.track.width, index.track.height);
    assert!(
        (w, h) == (want.width, want.height)
            || (w >= want.width && h >= want.height && w - want.width < 16 && h - want.height < 16),
        "{name} size {w}x{h} vs {}x{}",
        want.width,
        want.height
    );
    let dur = index.track.duration_ns.map_or(0.0, |d| d as f64 / 1e9);
    if want.duration_s > 0.0 {
        assert!(
            (dur - want.duration_s).abs() <= 1.0 / 15.0 + 1e-6,
            "{name} duration {dur} vs {}",
            want.duration_s
        );
    } else {
        assert!(dur > 0.0, "{name} has no duration");
    }
    assert_eq!(
        index.samples.len(),
        want.packets.len(),
        "{name} sample count"
    );
    for (i, (ours, theirs)) in index.samples.iter().zip(&want.packets).enumerate() {
        assert_eq!(ours.size, theirs.size, "{name} packet {i} size");
        assert_eq!(ours.is_key, theirs.key, "{name} packet {i} key flag");
        if theirs.pts_s.is_finite() {
            assert!(
                (ours.pts_ns as f64 / 1e9 - theirs.pts_s).abs() < 2e-6,
                "{name} packet {i} pts {} vs {}",
                ours.pts_ns,
                theirs.pts_s
            );
        }
        let bytes = fileid_video::demux::read_sample(&mut open(name), index, ours).unwrap();
        assert_eq!(crc32(&bytes), theirs.crc, "{name} packet {i} bytes");
    }
}

pub fn assert_picked_matches(name: &str, picked: &fileid_video::KeyframeSample, fraction: f64) {
    let want = reference(name);
    let start = want
        .packets
        .iter()
        .map(|p| p.pts_s)
        .fold(f64::INFINITY, f64::min);
    let start = if picked.container == fileid_video::Container::MpegTs {
        start
    } else {
        0.0
    };
    let target = start + want.duration_s * fraction;
    let candidate = want
        .packets
        .iter()
        .filter(|p| p.key && p.pts_s <= target + 1e-6)
        .max_by(|a, b| a.pts_s.total_cmp(&b.pts_s))
        .or_else(|| want.packets.iter().find(|p| p.key))
        .unwrap();
    assert!(
        picked.sample.is_key,
        "{name}: picked sample is not a key frame"
    );
    assert!(
        (picked.sample.pts_ns as f64 / 1e9 - candidate.pts_s).abs() < 0.07,
        "{name}: pts {} vs {}",
        picked.sample.pts_ns,
        candidate.pts_s
    );
    assert_eq!(crc32(&picked.data), candidate.crc, "{name}: sample bytes");
}

pub fn psnr(ours: &[u8], theirs: &[u8]) -> f64 {
    assert_eq!(ours.len(), theirs.len());
    let squares: f64 = ours
        .iter()
        .zip(theirs)
        .map(|(a, b)| f64::from(a.abs_diff(*b)).powi(2))
        .sum();
    if squares == 0.0 {
        return f64::INFINITY;
    }
    10.0 * (255.0f64 * 255.0 / (squares / ours.len() as f64)).log10()
}

pub fn crop_plane(plane: &fileid_video::frame::Plane) -> Vec<u8> {
    (0..plane.height)
        .flat_map(|y| plane.row(y).to_vec())
        .collect()
}

pub fn read_reference_file(name: &str) -> Vec<u8> {
    std::fs::read(fixture_dir().join(name)).unwrap_or_else(|e| panic!("{name}: {e}"))
}
