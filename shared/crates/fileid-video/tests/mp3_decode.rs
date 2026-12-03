//! The MP3 decoder against ffmpeg's decoder on files libmp3lame encodes: constant and variable bit rate,
//! every sample rate and bit rate, mono, stereo and joint stereo.

use std::path::{Path, PathBuf};
use std::process::Command;

use fileid_video::audio::mp3;

fn scratch() -> PathBuf {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("mp3-decode");
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

pub fn ffmpeg_floats(path: &Path) -> Vec<f32> {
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

pub fn encode(name: &str, seconds: f64, input_rate: u32, args: &[&str]) -> PathBuf {
    let path = scratch().join(name);
    let click = "0.8*lt(mod(t\\,0.37)\\,0.002)*(random(2)-0.5)";
    let source = format!(
        "aevalsrc=0.4*sin(2*PI*440*t)+0.2*sin(2*PI*3100*t)+0.1*sin(2*PI*(200+900*t)*t)+0.25*(random(0)-0.5)+{click}|0.3*sin(2*PI*660*t)+0.25*(random(1)-0.5)+{click}:s={input_rate}:d={seconds}:c=stereo"
    );
    let status = Command::new("ffmpeg")
        .args([
            "-v",
            "error",
            "-y",
            "-f",
            "lavfi",
            "-i",
            &source,
            "-c:a",
            "libmp3lame",
        ])
        .args(args)
        .arg(&path)
        .status()
        .expect("ffmpeg");
    assert!(status.success(), "ffmpeg could not encode {name}");
    path
}

pub fn assert_matches_ffmpeg(label: &str, path: &Path) {
    let data = std::fs::read(path).unwrap();
    let (layout, ours) = mp3::decode_f32(&data, 0, u64::MAX).unwrap();
    let reference = ffmpeg_floats(path);
    assert_eq!(
        ours.len(),
        reference.len(),
        "{label}: {} channels, sample counts differ",
        layout.channels
    );
    let (mut peak, mut worst, mut at) = (0f32, 0f32, 0);
    for (i, (a, b)) in ours.iter().zip(&reference).enumerate() {
        peak = peak.max(b.abs());
        if (a - b).abs() > worst {
            worst = (a - b).abs();
            at = i;
        }
    }
    let allowed = 1e-4f32.max(4e-7 * peak);
    assert!(
        worst <= allowed,
        "{label}: worst error {worst} at {at} of {} (peak {peak})",
        ours.len()
    );
}

#[test]
fn a_default_stereo_file_decodes_like_ffmpeg() {
    let path = encode("default.mp3", 3.0, 44100, &["-b:a", "128k"]);
    assert_matches_ffmpeg("default", &path);
}

const RATES: [u32; 9] = [48000, 44100, 32000, 24000, 22050, 16000, 12000, 11025, 8000];

fn bitrates(rate: u32) -> &'static [u32] {
    if rate >= 32000 {
        &[
            32, 40, 48, 56, 64, 80, 96, 112, 128, 160, 192, 224, 256, 320,
        ]
    } else {
        &[8, 16, 24, 32, 40, 48, 56, 64, 80, 96, 112, 128, 144, 160]
    }
}

#[test]
fn every_sample_rate_and_bit_rate_decodes_like_ffmpeg() {
    for rate in RATES {
        for &kbps in bitrates(rate) {
            let channels = if kbps % 3 == 0 { "1" } else { "2" };
            let name = format!("cbr-{rate}-{kbps}-{channels}.mp3");
            let path = encode(
                &name,
                1.2,
                44100,
                &[
                    "-ar",
                    &rate.to_string(),
                    "-ac",
                    channels,
                    "-b:a",
                    &format!("{kbps}k"),
                ],
            );
            assert_matches_ffmpeg(&name, &path);
        }
    }
}

#[test]
fn mono_stereo_and_joint_stereo_decode_like_ffmpeg() {
    for rate in [44100, 22050, 8000] {
        for (mode, extra) in [
            ("mono", vec!["-ac", "1"]),
            ("stereo", vec!["-ac", "2", "-joint_stereo", "0"]),
            ("joint", vec!["-ac", "2", "-joint_stereo", "1"]),
        ] {
            let name = format!("mode-{rate}-{mode}.mp3");
            let mut args = vec![
                "-ar".to_string(),
                rate.to_string(),
                "-b:a".into(),
                (if rate > 24000 { "128k" } else { "64k" }).into(),
            ];
            args.extend(extra.iter().map(|s| s.to_string()));
            let refs: Vec<&str> = args.iter().map(String::as_str).collect();
            let path = encode(&name, 2.0, 44100, &refs);
            assert_matches_ffmpeg(&name, &path);
        }
    }
}

#[test]
fn variable_bit_rate_and_average_bit_rate_decode_like_ffmpeg() {
    for rate in [44100, 22050, 11025] {
        for q in ["0", "4", "9"] {
            let name = format!("vbr-{rate}-{q}.mp3");
            let path = encode(&name, 2.0, 44100, &["-ar", &rate.to_string(), "-q:a", q]);
            assert_matches_ffmpeg(&name, &path);
        }
        let name = format!("abr-{rate}.mp3");
        let path = encode(
            &name,
            2.0,
            44100,
            &[
                "-ar",
                &rate.to_string(),
                "-abr",
                "1",
                "-b:a",
                if rate > 24000 { "96k" } else { "40k" },
            ],
        );
        assert_matches_ffmpeg(&name, &path);
    }
}
