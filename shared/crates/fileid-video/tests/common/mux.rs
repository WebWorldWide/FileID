//! Audio-and-video fixtures for the muxer tests, made once with the local ffmpeg and reused.

use std::path::{Path, PathBuf};
use std::process::Command;

const CLIPS: [(&str, &[&str]); 4] = [
    (
        "av_h264_aac.mkv",
        &["-c:v", "libx264", "-bf", "2", "-g", "15", "-c:a", "aac"],
    ),
    (
        "av_vp9_opus.webm",
        &[
            "-c:v",
            "libvpx-vp9",
            "-g",
            "15",
            "-b:v",
            "200k",
            "-c:a",
            "libopus",
        ],
    ),
    (
        "av_vp8_opus.webm",
        &[
            "-c:v", "libvpx", "-g", "15", "-b:v", "200k", "-c:a", "libopus",
        ],
    ),
    (
        "av_h264_flac.mkv",
        &["-c:v", "libx264", "-g", "15", "-c:a", "flac"],
    ),
];

pub fn mux_fixture_dir() -> PathBuf {
    static GENERATING: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _guard = GENERATING.lock().unwrap_or_else(|e| e.into_inner());
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("mux-fixtures");
    if dir.join(".complete").exists() {
        return dir;
    }
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    for (name, codecs) in CLIPS {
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
            .args(["-pix_fmt", "yuv420p", "-shortest"])
            .arg(dir.join(name))
            .status()
            .unwrap_or_else(|e| panic!("ffmpeg is needed to make test clips: {e}"));
        assert!(status.success(), "ffmpeg could not make {name}");
    }
    std::fs::write(dir.join(".complete"), b"").unwrap();
    dir
}

pub fn clip_names() -> Vec<&'static str> {
    CLIPS.iter().map(|(name, _)| *name).collect()
}

pub struct ProbedPacket {
    pub stream: usize,
    pub pts_s: f64,
    pub key: bool,
}

pub fn ffprobe_packets(path: &Path) -> Vec<ProbedPacket> {
    let out = Command::new("ffprobe")
        .args([
            "-v",
            "error",
            "-show_entries",
            "packet=stream_index,pts_time,flags",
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
        .filter_map(|line| {
            let mut f = line.split(',');
            Some(ProbedPacket {
                stream: f.next()?.parse().ok()?,
                pts_s: f.next()?.parse().ok()?,
                key: f.next()?.starts_with('K'),
            })
        })
        .collect()
}

/// ffmpeg decodes every stream of `path`; any complaint on stderr fails the clip.
pub fn decode_errors(path: &Path) -> String {
    let out = Command::new("ffmpeg")
        .args(["-v", "error", "-i"])
        .arg(path)
        .args(["-f", "null", "-"])
        .output()
        .expect("ffmpeg");
    String::from_utf8_lossy(&out.stderr).into_owned()
}

pub fn probe_field(path: &Path, entry: &str) -> String {
    let out = Command::new("ffprobe")
        .args(["-v", "error", "-show_entries", entry, "-of", "csv=p=0"])
        .arg(path)
        .output()
        .expect("ffprobe");
    String::from_utf8_lossy(&out.stdout).trim().to_owned()
}
