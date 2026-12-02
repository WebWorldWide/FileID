//! FLAC, PCM and resampling against what ffmpeg decodes from the same generated files.

mod common;

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::AtomicBool;

use fileid_video::audio::{flac, to_mono_16k, wav};
use fileid_video::demux::matroska::streams::{TrackKind, scan};

fn scratch() -> PathBuf {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("audio-decode");
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn ffmpeg(args: &[&str]) {
    let status = Command::new("ffmpeg")
        .args(["-v", "error", "-y"])
        .args(args)
        .status()
        .expect("ffmpeg");
    assert!(status.success(), "ffmpeg {args:?}");
}

/// 2.5 seconds of tones plus noise, so every predictor order and residual size is exercised.
fn make(name: &str, rate: u32, channels: u32, codec_args: &[&str]) -> PathBuf {
    let path = scratch().join(name);
    let layout = if channels == 1 { "mono" } else { "stereo" };
    let left = "0.4*sin(2*PI*440*t)+0.2*sin(2*PI*3100*t)+0.1*(random(0)-0.5)";
    let right = "0.3*sin(2*PI*660*t)+0.1*(random(1)-0.5)";
    let expressions = if channels == 1 {
        left.to_owned()
    } else {
        format!("{left}|{right}")
    };
    let source = format!("aevalsrc={expressions}:s={rate}:d=2.5:c={layout}");
    let mut args = vec!["-f", "lavfi", "-i", &source];
    args.extend_from_slice(codec_args);
    args.push(path.to_str().unwrap());
    ffmpeg(&args);
    path
}

fn reference(path: &Path, format: &str) -> Vec<u8> {
    let out = Command::new("ffmpeg")
        .args(["-v", "error", "-i"])
        .arg(path)
        .args(["-f", format, "-"])
        .output()
        .unwrap();
    assert!(out.status.success());
    out.stdout
}

fn s16(bytes: &[u8]) -> Vec<i16> {
    bytes
        .as_chunks::<2>()
        .0
        .iter()
        .map(|b| i16::from_le_bytes([b[0], b[1]]))
        .collect()
}

#[test]
fn flac_matches_ffmpeg_sample_for_sample_at_every_compression_level_and_channel_mode() {
    let mut cases: Vec<(String, Vec<&str>)> = (0..=12)
        .map(|level| {
            (
                format!("level{level}.flac"),
                vec![
                    "-c:a",
                    "flac",
                    "-compression_level",
                    Box::leak(level.to_string().into_boxed_str()),
                ],
            )
        })
        .collect();
    for mode in ["indep", "left_side", "right_side", "mid_side"] {
        cases.push((
            format!("{mode}.flac"),
            vec!["-c:a", "flac", "-ch_mode", mode, "-frame_size", "1000"],
        ));
    }
    cases.push((
        "odd_block.flac".into(),
        vec![
            "-c:a",
            "flac",
            "-frame_size",
            "4607",
            "-compression_level",
            "8",
        ],
    ));
    for (name, args) in cases {
        let path = make(&name, 44_100, 2, &args);
        let ours = flac::decode(&std::fs::read(&path).unwrap(), 0, u64::MAX).unwrap();
        assert_eq!((ours.sample_rate, ours.channels), (44_100, 2), "{name}");
        assert_eq!(ours.samples, s16(&reference(&path, "s16le")), "{name}");
    }
}

#[test]
fn flac_at_24_bits_and_other_rates_scales_exactly() {
    for (name, rate, channels) in [
        ("deep.flac", 48_000, 2),
        ("mono22.flac", 22_050, 1),
        ("low.flac", 8_000, 1),
    ] {
        let path = make(
            name,
            rate,
            channels,
            &["-c:a", "flac", "-sample_fmt", "s32", "-strict", "-2"],
        );
        let ours = flac::decode(&std::fs::read(&path).unwrap(), 0, u64::MAX).unwrap();
        let wide: Vec<i16> = reference(&path, "s32le")
            .as_chunks::<4>()
            .0
            .iter()
            .map(|b| (i32::from_le_bytes([b[0], b[1], b[2], b[3]]) >> 16) as i16)
            .collect();
        assert_eq!(ours.sample_rate, rate, "{name}");
        assert_eq!(ours.samples, wide, "{name}");
    }
}

#[test]
fn a_flac_window_returns_exactly_the_requested_frames() {
    let path = make(
        "window.flac",
        16_000,
        1,
        &["-c:a", "flac", "-frame_size", "1024"],
    );
    let data = std::fs::read(&path).unwrap();
    let all = flac::decode(&data, 0, u64::MAX).unwrap();
    let part = flac::decode(&data, 3000, 5000).unwrap();
    assert_eq!(part.samples, all.samples[3000..8000]);
    assert!(
        flac::decode(&data, 10_000_000, 10)
            .unwrap()
            .samples
            .is_empty()
    );
}

#[test]
fn damaged_flac_is_an_error_never_a_panic_or_wrong_audio() {
    let path = make("damaged.flac", 16_000, 1, &["-c:a", "flac"]);
    let data = std::fs::read(&path).unwrap();
    let mut first_frame = 4;
    while data[first_frame] & 0x80 == 0 {
        first_frame += 4 + data[first_frame + 1..first_frame + 4]
            .iter()
            .fold(0usize, |a, b| (a << 8) | usize::from(*b));
    }
    first_frame += 4 + data[first_frame + 1..first_frame + 4]
        .iter()
        .fold(0usize, |a, b| (a << 8) | usize::from(*b));
    for at in (first_frame..data.len()).step_by(211) {
        let mut broken = data.clone();
        broken[at] ^= 0x55;
        assert!(
            flac::decode(&broken, 0, u64::MAX).is_err(),
            "flipped byte {at}"
        );
    }
    for cut in (4..data.len()).step_by(997) {
        let _ = flac::decode(&data[..cut], 0, u64::MAX);
    }
}

#[test]
fn pcm_wave_files_match_ffmpeg() {
    for (codec, format) in [
        ("pcm_s16le", "s16le"),
        ("pcm_u8", "s16le"),
        ("pcm_s24le", "s32le"),
        ("pcm_f32le", "s16le"),
    ] {
        let path = make(&format!("{codec}.wav"), 32_000, 2, &["-c:a", codec]);
        let ours = wav::decode(&std::fs::read(&path).unwrap(), 0, u64::MAX).unwrap();
        let theirs: Vec<i16> = if format == "s32le" {
            reference(&path, format)
                .as_chunks::<4>()
                .0
                .iter()
                .map(|b| (i32::from_le_bytes([b[0], b[1], b[2], b[3]]) >> 16) as i16)
                .collect()
        } else {
            s16(&reference(&path, format))
        };
        assert_eq!(ours.samples.len(), theirs.len(), "{codec}");
        let worst = ours
            .samples
            .iter()
            .zip(&theirs)
            .map(|(a, b)| (i32::from(*a) - i32::from(*b)).abs())
            .max()
            .unwrap();
        assert!(
            worst
                <= if codec == "pcm_f32le" || codec == "pcm_u8" {
                    256
                } else {
                    0
                },
            "{codec}: {worst}"
        );
    }
}

#[test]
fn flac_inside_matroska_decodes_to_the_same_samples() {
    let dir = common::mux::mux_fixture_dir();
    let path = dir.join("av_h264_flac.mkv");
    let file = scan(std::fs::File::open(&path).unwrap(), &AtomicBool::new(false)).unwrap();
    let track = file
        .tracks
        .iter()
        .find(|t| t.kind == TrackKind::Audio)
        .unwrap();
    let data = std::fs::read(&path).unwrap();
    let decoder = flac::Decoder::from_matroska_private(&track.codec_private).unwrap();
    let mut samples = Vec::new();
    for p in file.packets.iter().filter(|p| p.track == track.number) {
        let frame = decoder
            .decode_frame(&data[p.offset as usize..(p.offset + u64::from(p.size)) as usize])
            .unwrap();
        flac::interleave(&frame, &mut samples).unwrap();
    }
    let theirs = s16(&Command::new("ffmpeg")
        .args(["-v", "error", "-i"])
        .arg(&path)
        .args(["-map", "0:a", "-f", "s16le", "-"])
        .output()
        .unwrap()
        .stdout);
    assert_eq!(samples, theirs);
}

#[test]
fn resampling_a_decoded_file_to_speech_rate_gives_the_expected_length() {
    let path = make("speech.flac", 44_100, 2, &["-c:a", "flac"]);
    let pcm = flac::decode(&std::fs::read(&path).unwrap(), 0, u64::MAX).unwrap();
    let mono = to_mono_16k(&pcm);
    assert!((mono.len() as i64 - 40_000).abs() <= 2, "{}", mono.len());
    let reference = s16(&Command::new("ffmpeg")
        .args(["-v", "error", "-i"])
        .arg(&path)
        .args(["-ac", "1", "-ar", "16000", "-f", "s16le", "-"])
        .output()
        .unwrap()
        .stdout);
    let rms =
        |v: &[i16]| (v.iter().map(|s| f64::from(*s).powi(2)).sum::<f64>() / v.len() as f64).sqrt();
    let (ours, theirs) = (rms(&mono[2000..38_000]), rms(&reference[2000..38_000]));
    assert!((ours - theirs).abs() / theirs < 0.05, "{ours} vs {theirs}");
}
