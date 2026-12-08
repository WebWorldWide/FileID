//! Streams of random but valid Layer III frames (every block type, mixed blocks, every Huffman table, intensity and
//! mid/side stereo, the bit reservoir, MPEG-1, 2 and 2.5) decoded by this crate and by ffmpeg.

mod common;

use std::path::PathBuf;

use common::mp3_gen::{Options, generate};
use fileid_video::audio::mp3;

fn scratch() -> PathBuf {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("mp3-generated");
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

fn check(label: &str, options: &Options) -> Result<(), String> {
    let data = generate(options);
    let path = scratch().join(format!("{label}.mp3"));
    std::fs::write(&path, &data).unwrap();
    let (_, ours) =
        mp3::decode_f32(&data, 0, u64::MAX).map_err(|e| format!("{label}: ours failed: {e}"))?;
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
        if (a - b).abs() > worst || a.is_nan() {
            worst = if a.is_nan() {
                f32::INFINITY
            } else {
                (a - b).abs()
            };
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

fn run(cases: Vec<(String, Options)>) {
    let failures: Vec<String> = cases
        .iter()
        .filter_map(|(label, o)| check(label, o).err())
        .collect();
    assert!(
        failures.is_empty(),
        "{} of {} failed:\n{}",
        failures.len(),
        cases.len(),
        failures.join("\n")
    );
}

#[test]
fn long_blocks_only_in_every_mode_match_ffmpeg() {
    let mut cases = Vec::new();
    for version in 0..3 {
        for mode in 0..4 {
            let o = Options {
                version,
                rate_slot: version,
                bitrate_index: if version == 0 { 10 } else { 12 },
                mode,
                switching: false,
                reservoir: false,
                seed: (version * 10 + mode + 1) as u64,
                ..Options::default()
            };
            cases.push((format!("long-{version}-{mode}"), o));
        }
    }
    run(cases);
}

#[test]
fn every_block_type_and_the_bit_reservoir_match_ffmpeg() {
    let mut cases = Vec::new();
    for version in 0..3 {
        for slot in 0..3 {
            for mode in [0, 3] {
                for seed in 1..=3u64 {
                    let o = Options {
                        version,
                        rate_slot: slot,
                        bitrate_index: if version == 0 { 12 } else { 13 },
                        mode,
                        mixed: false,
                        seed: seed * 100 + (version * 3 + slot) as u64,
                        ..Options::default()
                    };
                    cases.push((format!("blocks-{version}-{slot}-{mode}-{seed}"), o));
                }
            }
        }
    }
    run(cases);
}

#[test]
fn mixed_blocks_match_ffmpeg() {
    let mut cases = Vec::new();
    for version in 0..3 {
        for slot in 0..3 {
            let o = Options {
                version,
                rate_slot: slot,
                bitrate_index: if version == 0 { 12 } else { 13 },
                mode: 0,
                mixed: true,
                frames: 40,
                seed: 7 + (version * 3 + slot) as u64,
                ..Options::default()
            };
            cases.push((format!("mixed-{version}-{slot}"), o));
        }
    }
    run(cases);
}

#[test]
fn mid_side_and_intensity_stereo_match_ffmpeg() {
    let mut cases = Vec::new();
    for version in 0..3 {
        for slot in 0..3 {
            for ext in 0..4u8 {
                for seed in 1..=2u64 {
                    let o = Options {
                        version,
                        rate_slot: slot,
                        bitrate_index: if version == 0 { 12 } else { 13 },
                        mode: 1,
                        mode_ext: Some(ext),
                        mixed: true,
                        frames: 30,
                        seed: seed * 1000 + u64::from(ext) * 10 + (version * 3 + slot) as u64,
                        ..Options::default()
                    };
                    cases.push((format!("joint-{version}-{slot}-{ext}-{seed}"), o));
                }
            }
        }
    }
    run(cases);
}
