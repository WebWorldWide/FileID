//! Layer I and II against ffmpeg: files its mp2 encoder writes and streams of random valid frames.

mod common;

use std::path::PathBuf;

use common::mpeg12_gen::{Options, generate};
use fileid_video::audio::mp3;

fn scratch() -> PathBuf {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("mpeg12-decode");
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn ffmpeg_floats(path: &std::path::Path) -> Vec<f32> {
    let out = std::process::Command::new("ffmpeg")
        .args(["-v", "error", "-cpuflags", "0", "-i"])
        .arg(path)
        .args(["-f", "f32le", "-acodec", "pcm_f32le", "-"])
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "ffmpeg: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    out.stdout
        .as_chunks::<4>()
        .0
        .iter()
        .map(|b| f32::from_le_bytes(*b))
        .collect()
}

fn check(label: &str, data: &[u8]) -> Result<(), String> {
    let path = scratch().join(format!("{label}.mp2"));
    std::fs::write(&path, data).unwrap();
    let (_, ours) =
        mp3::decode_f32(data, 0, u64::MAX).map_err(|e| format!("{label}: ours failed: {e}"))?;
    let reference = ffmpeg_floats(&path);
    if ours.len() != reference.len() {
        return Err(format!(
            "{label}: {} samples against ffmpeg's {}",
            ours.len(),
            reference.len()
        ));
    }
    let (mut peak, mut worst, mut at) = (0f32, 0f32, 0);
    for (i, (a, b)) in ours.iter().zip(&reference).enumerate() {
        peak = peak.max(b.abs());
        if (a - b).abs() > worst {
            worst = (a - b).abs();
            at = i;
        }
    }
    if worst > 1e-4f32.max(4e-7 * peak) {
        return Err(format!(
            "{label}: worst error {worst} at sample {at} of {} (peak {peak})",
            ours.len()
        ));
    }
    Ok(())
}

fn run(results: Vec<Result<(), String>>) {
    let failures: Vec<String> = results.into_iter().filter_map(Result::err).collect();
    assert!(
        failures.is_empty(),
        "{} failed:\n{}",
        failures.len(),
        failures.join("\n")
    );
}

#[test]
fn files_ffmpeg_encodes_as_layer_two_decode_like_ffmpeg() {
    let mut results = Vec::new();
    for (rate, kbps, channels) in [
        (44100, "128k", "2"),
        (48000, "192k", "2"),
        (32000, "64k", "1"),
        (24000, "64k", "2"),
        (22050, "32k", "1"),
        (16000, "48k", "2"),
    ] {
        let name = format!("enc-{rate}-{kbps}-{channels}.mp2");
        let path = scratch().join(&name);
        let status = std::process::Command::new("ffmpeg")
            .args([
                "-v",
                "error",
                "-y",
                "-f",
                "lavfi",
                "-i",
                "sine=frequency=440:duration=2,aeval=val(0)+0.3*random(0)-0.15:c=mono",
            ])
            .args([
                "-ar",
                &rate.to_string(),
                "-ac",
                channels,
                "-b:a",
                kbps,
                "-c:a",
                "mp2",
            ])
            .arg(&path)
            .status()
            .unwrap();
        assert!(status.success());
        results.push(check(&name, &std::fs::read(&path).unwrap()));
    }
    run(results);
}

#[test]
fn random_layer_one_and_two_streams_decode_like_ffmpeg() {
    let mut results = Vec::new();
    for layer in [1u8, 2] {
        for version in 0..3 {
            if layer == 1 && version == 2 {
                continue;
            }
            for slot in 0..3 {
                for (mode, ext) in [(0, 0), (1, 0), (1, 1), (1, 2), (1, 3), (2, 0), (3, 0)] {
                    let bitrate_index = match (layer, version) {
                        (1, 0) => 10,
                        (2, 0) => 10,
                        _ => 12,
                    };
                    let o = Options {
                        layer,
                        version,
                        rate_slot: slot,
                        bitrate_index,
                        mode,
                        mode_ext: ext,
                        frames: 8,
                        seed: (layer as u64) * 1000
                            + (version * 30 + slot * 10) as u64
                            + mode as u64
                            + ext as u64 * 7,
                    };
                    let name = format!("rand-{layer}-{version}-{slot}-{mode}-{ext}");
                    results.push(check(&name, &generate(&o)));
                }
            }
        }
    }
    run(results);
}
