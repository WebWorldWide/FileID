//! The Opus decoder against libopus (through ffmpeg) on generated speech-like and music-like clips.
//!
//! libopus writes 16-bit samples through ffmpeg, so a perfect decoder differs from it by rounding only, which is
//! about 100 dB below full scale; the thresholds here sit well above that and far below the RFC 6716 tolerance.

mod common;

use std::sync::Mutex;

use common::opus::{compare, make, modes};
use fileid_video::audio::opus::Decoder;
use fileid_video::audio::opus::stream::{Head, packet_samples, read_ogg};

const MIN_DB: f64 = 90.0;

/// Concealed audio is not normative and differs by a few 16-bit steps between libopus versions.
const MIN_DB_CONCEALED: f64 = 60.0;

struct Case {
    name: String,
    kind: &'static str,
    channels: u32,
    args: Vec<String>,
}

fn run(cases: Vec<Case>) -> (f64, usize, String) {
    run_at_least(cases, MIN_DB)
}

fn run_at_least(cases: Vec<Case>, min_db: f64) -> (f64, usize, String) {
    let work = Mutex::new(cases);
    let results = Mutex::new(Vec::new());
    std::thread::scope(|scope| {
        for _ in 0..4 {
            scope.spawn(|| {
                while let Some(case) = work.lock().unwrap().pop() {
                    let args: Vec<&str> = case.args.iter().map(String::as_str).collect();
                    let path = make(&case.name, case.kind, case.channels, 4.0, &args);
                    let snr = compare(&path, case.channels);
                    let (changes, kinds) = modes(&path);
                    results
                        .lock()
                        .unwrap()
                        .push((case.name, snr, changes, kinds));
                }
            });
        }
    });
    let results = results.into_inner().unwrap();
    let mut seen = String::new();
    let mut switches = 0;
    let mut worst = f64::MAX;
    let failures: Vec<String> = results
        .iter()
        .filter(|r| r.1 < min_db)
        .map(|r| format!("{}: {:.1} dB", r.0, r.1))
        .collect();
    assert!(
        failures.is_empty(),
        "{} of {} clips below {min_db} dB: {failures:?}",
        failures.len(),
        results.len()
    );
    for (_, snr, changes, kinds) in &results {
        worst = worst.min(*snr);
        switches += changes;
        for k in kinds.chars() {
            if !seen.contains(k) {
                seen.push(k);
            }
        }
    }
    (worst, switches, seen)
}

fn case(name: &str, kind: &'static str, channels: u32, args: &[&str]) -> Case {
    Case {
        name: name.to_owned(),
        kind,
        channels,
        args: args.iter().map(|a| (*a).to_owned()).collect(),
    }
}

#[test]
fn every_bitrate_application_and_channel_count_matches_libopus() {
    let mut cases = Vec::new();
    for channels in [1u32, 2] {
        for kind in ["speech", "music", "mixed"] {
            for bitrate in [
                "6k", "9k", "12k", "16k", "24k", "32k", "48k", "64k", "128k", "256k",
            ] {
                for application in ["voip", "audio", "lowdelay"] {
                    let name = format!("{kind}-{channels}-{application}-{bitrate}.opus");
                    cases.push(case(
                        &name,
                        kind,
                        channels,
                        &["-b:a", bitrate, "-application", application],
                    ));
                }
            }
        }
    }
    let (worst, switches, seen) = run(cases);
    eprintln!("worst {worst:.1} dB, {switches} mode switches, modes {seen}");
    assert!(
        switches > 0 && seen.len() == 3,
        "the clips must exercise SILK, hybrid and CELT frames and switches between them"
    );
}

#[test]
fn stereo_at_the_top_bitrates_matches_libopus() {
    let cases = ["300k", "400k", "510k"]
        .iter()
        .flat_map(|b| {
            ["speech", "music"].map(|k| {
                case(
                    &format!("{k}-top-{b}.opus"),
                    k,
                    2,
                    &["-b:a", b, "-application", "audio"],
                )
            })
        })
        .collect();
    run(cases);
}

#[test]
fn every_frame_duration_matches_libopus() {
    let mut cases = Vec::new();
    for duration in ["2.5", "5", "10", "20", "40", "60", "80", "100", "120"] {
        for application in ["voip", "audio", "lowdelay"] {
            for (kind, channels) in [("speech", 1u32), ("music", 2), ("mixed", 1)] {
                for bitrate in ["12k", "32k", "96k"] {
                    let name = format!("dur{duration}-{kind}-{application}-{bitrate}.opus");
                    cases.push(case(
                        &name,
                        kind,
                        channels,
                        &[
                            "-b:a",
                            bitrate,
                            "-application",
                            application,
                            "-frame_duration",
                            duration,
                        ],
                    ));
                }
            }
        }
    }
    run(cases);
}

#[test]
fn bandwidth_limits_in_band_fec_and_constant_bitrate_match_libopus() {
    let mut cases = Vec::new();
    for cutoff in ["4000", "6000", "8000", "12000", "20000"] {
        for kind in ["speech", "music"] {
            cases.push(case(
                &format!("cutoff{cutoff}-{kind}.opus"),
                kind,
                1,
                &["-b:a", "24k", "-cutoff", cutoff],
            ));
        }
    }
    for loss in ["5", "15", "30"] {
        for (kind, channels) in [("speech", 1u32), ("speech", 2), ("mixed", 1)] {
            for bitrate in ["16k", "32k"] {
                let name = format!("fec{loss}-{kind}-{channels}-{bitrate}.opus");
                cases.push(case(
                    &name,
                    kind,
                    channels,
                    &[
                        "-b:a",
                        bitrate,
                        "-application",
                        "voip",
                        "-packet_loss",
                        loss,
                        "-fec",
                        "1",
                    ],
                ));
            }
        }
    }
    for vbr in ["off", "constrained"] {
        for kind in ["speech", "music"] {
            cases.push(case(
                &format!("vbr-{vbr}-{kind}.opus"),
                kind,
                2,
                &["-b:a", "40k", "-vbr", vbr],
            ));
        }
    }
    run(cases);
}

#[test]
fn discontinuous_transmission_is_concealed_like_libopus() {
    let mut cases = Vec::new();
    for (channels, application) in [(1u32, "voip"), (2, "voip"), (1, "audio"), (1, "lowdelay")] {
        for bitrate in ["12k", "24k", "48k"] {
            let name = format!("dtx-{channels}-{application}-{bitrate}.opus");
            cases.push(case(
                &name,
                "gapped",
                channels,
                &["-b:a", bitrate, "-application", application, "-dtx", "1"],
            ));
        }
    }
    run_at_least(cases, MIN_DB_CONCEALED);
    let path = make(
        "dtx-check.opus",
        "gapped",
        1,
        4.0,
        &["-b:a", "16k", "-application", "voip", "-dtx", "1"],
    );
    let ogg = read_ogg(&std::fs::read(path).unwrap()).unwrap();
    assert!(
        ogg.packets.iter().any(|p| p.len() <= 2),
        "the encoder must have gone discontinuous"
    );
}

#[test]
fn packets_of_every_frame_count_are_split_correctly() {
    let path = make(
        "packets-120.opus",
        "speech",
        1,
        3.0,
        &["-b:a", "16k", "-frame_duration", "120"],
    );
    let ogg = read_ogg(&std::fs::read(path).unwrap()).unwrap();
    assert!(
        ogg.packets.iter().any(|p| p[0] & 3 == 3),
        "ffmpeg writes code 3 packets for 120 ms"
    );
    for packet in &ogg.packets {
        assert_eq!(packet_samples(packet), Some(5760));
    }
}

#[test]
fn a_header_with_other_than_mono_or_stereo_is_left_to_the_system_decoder() {
    let mut head = *b"OpusHead\x01\x02\x38\x01\x80\xbb\x00\x00\x00\x00\x00";
    assert_eq!(Head::parse(&head).unwrap().channels, 2);
    head[9] = 6;
    assert!(Head::parse(&head).is_err());
    head[9] = 2;
    head[18] = 1;
    assert!(Head::parse(&head).is_err());
    assert!(Decoder::new(3).is_none());
}
