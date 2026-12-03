//! The Matroska writer and the whole-file reader, against our own output and against ffmpeg's.

mod common;

use std::fs::File;
use std::io::Cursor;
use std::process::Command;
use std::sync::atomic::AtomicBool;

use common::mux::{clip_names, decode_errors, ffprobe_packets, mux_fixture_dir, probe_field};
use fileid_video::demux::matroska::streams::{MatroskaFile, TrackKind, scan};
use fileid_video::mux::matroska::{DocType, Kind, MatroskaWriter, Packet, TrackSpec, copy_packets};
use fileid_video::mux::window;
use fileid_video::{Container, Error};

static NEVER: AtomicBool = AtomicBool::new(false);

fn specs_of(file: &MatroskaFile) -> Vec<TrackSpec> {
    file.tracks
        .iter()
        .filter(|t| t.kind != TrackKind::Other)
        .map(|t| TrackSpec {
            number: t.number,
            kind: if t.kind == TrackKind::Video {
                Kind::Video
            } else {
                Kind::Audio
            },
            codec_id: t.codec_id.clone(),
            codec_private: t.codec_private.clone(),
            width: t.width,
            height: t.height,
            sample_rate: t.sample_rate,
            channels: t.channels,
            bit_depth: t.bit_depth,
            default_duration_ns: t.default_duration_ns,
            codec_delay_ns: t.codec_delay_ns,
            seek_preroll_ns: t.seek_preroll_ns,
            language: t.language.clone(),
            roll_degrees: t.roll_degrees,
        })
        .collect()
}

fn copy_whole(path: &std::path::Path, doc: DocType) -> Vec<u8> {
    let file = scan(File::open(path).unwrap(), &NEVER).unwrap();
    let writer =
        MatroskaWriter::new(Cursor::new(Vec::new()), doc, specs_of(&file), "fileid-test").unwrap();
    copy_packets(
        writer,
        &file.packets,
        File::open(path).unwrap(),
        0,
        file.duration_ns,
        &NEVER,
    )
    .unwrap()
    .into_inner()
}

#[test]
fn synthetic_packets_survive_a_write_and_a_scan() {
    let mut video = TrackSpec::video(1, "V_VP8", vec![], 64, 48);
    video.default_duration_ns = 40_000_000;
    let mut audio = TrackSpec::audio(2, "A_OPUS", vec![1, 2, 3], 48000.0, 2);
    audio.codec_delay_ns = 6_500_000;
    audio.seek_preroll_ns = 80_000_000;
    let mut writer = MatroskaWriter::new(
        Cursor::new(Vec::new()),
        DocType::WebM,
        vec![video, audio],
        "t",
    )
    .unwrap();
    let mut expected = Vec::new();
    for i in 0..200u32 {
        let data: Vec<u8> = (0..(10 + i % 50)).map(|b| (b ^ i) as u8).collect();
        let pts = i64::from(i) * 40_000_000;
        writer
            .write_packet(Packet {
                track: 1,
                pts_ns: pts,
                duration_ns: None,
                key: i % 25 == 0,
                data: &data,
            })
            .unwrap();
        expected.push((1u64, pts / 1_000_000, i % 25 == 0, data));
        let audio_data = vec![i as u8; 20];
        writer
            .write_packet(Packet {
                track: 2,
                pts_ns: pts,
                duration_ns: None,
                key: true,
                data: &audio_data,
            })
            .unwrap();
        expected.push((2, pts / 1_000_000, true, audio_data));
    }
    let bytes = writer.finish(Some(8_000_000_000)).unwrap().into_inner();
    let file = scan(Cursor::new(&bytes), &NEVER).unwrap();
    assert_eq!(file.container, Container::WebM);
    assert_eq!(file.duration_ns, Some(8_000_000_000));
    assert_eq!(file.tracks.len(), 2);
    assert_eq!((file.tracks[0].width, file.tracks[0].height), (64, 48));
    assert_eq!(file.tracks[1].channels, 2);
    assert_eq!(file.tracks[1].sample_rate, 48000.0);
    assert_eq!(file.tracks[1].codec_delay_ns, 6_500_000);
    assert_eq!(file.tracks[1].codec_private, [1, 2, 3]);
    assert_eq!(file.packets.len(), expected.len());
    for (got, want) in file.packets.iter().zip(&expected) {
        assert_eq!(got.track, want.0);
        assert_eq!(got.pts_ns / 1_000_000, want.1);
        assert_eq!(got.key, want.2);
        assert_eq!(
            &bytes[got.offset as usize..got.offset as usize + got.size as usize],
            want.3.as_slice()
        );
    }
    let index = fileid_video::demux::index(
        &mut fileid_video::io::BoundedReader::new(Cursor::new(&bytes)).unwrap(),
        fileid_video::demux::Stop::Never,
    )
    .unwrap();
    assert_eq!(index.samples.iter().filter(|s| s.is_key).count(), 8);
}

#[test]
fn bi_directional_timestamps_inside_a_cluster_keep_their_order() {
    let video = TrackSpec::video(1, "V_MPEG4/ISO/AVC", vec![], 64, 48);
    let mut writer =
        MatroskaWriter::new(Cursor::new(Vec::new()), DocType::Matroska, vec![video], "t").unwrap();
    for pts in [0i64, 120, 40, 80, 240, 160, 200] {
        writer
            .write_packet(Packet {
                track: 1,
                pts_ns: pts * 1_000_000,
                duration_ns: None,
                key: pts == 0,
                data: &[pts as u8],
            })
            .unwrap();
    }
    let bytes = writer.finish(None).unwrap().into_inner();
    let file = scan(Cursor::new(bytes), &NEVER).unwrap();
    let times: Vec<_> = file.packets.iter().map(|p| p.pts_ns / 1_000_000).collect();
    assert_eq!(times, [0, 120, 40, 80, 240, 160, 200]);
}

#[test]
fn the_writer_refuses_what_it_cannot_write_faithfully() {
    let h264 = TrackSpec::video(1, "V_MPEG4/ISO/AVC", vec![], 64, 48);
    let refused = MatroskaWriter::new(
        Cursor::new(Vec::new()),
        DocType::WebM,
        vec![h264.clone()],
        "t",
    );
    assert!(matches!(refused, Err(Error::Refused(_))));
    let twice = MatroskaWriter::new(
        Cursor::new(Vec::new()),
        DocType::Matroska,
        vec![h264.clone(), h264.clone()],
        "t",
    );
    assert!(matches!(twice, Err(Error::Refused(_))));
    let mut writer =
        MatroskaWriter::new(Cursor::new(Vec::new()), DocType::Matroska, vec![h264], "t").unwrap();
    let packet = |track, pts_ns| Packet {
        track,
        pts_ns,
        duration_ns: None,
        key: true,
        data: &[1],
    };
    assert!(matches!(
        writer.write_packet(packet(9, 0)),
        Err(Error::Refused(_))
    ));
    assert!(matches!(
        writer.write_packet(packet(1, -1_000_000)),
        Err(Error::Refused(_))
    ));
}

#[test]
fn scanning_real_files_agrees_with_ffprobe() {
    let dir = mux_fixture_dir();
    for name in clip_names() {
        let path = dir.join(name);
        let file = scan(File::open(&path).unwrap(), &NEVER).unwrap();
        let reference = ffprobe_packets(&path);
        for (stream_index, track) in file.tracks.iter().enumerate() {
            let mut ours: Vec<_> = file
                .packets
                .iter()
                .filter(|p| p.track == track.number)
                .collect();
            let mut theirs: Vec<_> = reference
                .iter()
                .filter(|p| p.stream == stream_index)
                .collect();
            assert_eq!(ours.len(), theirs.len(), "{name} track {}", track.number);
            ours.sort_by_key(|p| p.pts_ns);
            theirs.sort_by(|a, b| a.pts_s.total_cmp(&b.pts_s));
            let (first_ours, first_theirs) = (ours[0].pts_ns as f64 / 1e9, theirs[0].pts_s);
            for (a, b) in ours.iter().zip(&theirs) {
                let gap = (a.pts_ns as f64 / 1e9 - first_ours) - (b.pts_s - first_theirs);
                assert!(gap.abs() < 0.0015, "{name}: {} vs {}", a.pts_ns, b.pts_s);
            }
            let keys = |v: &[&fileid_video::demux::matroska::streams::PacketRef]| {
                v.iter().filter(|p| p.key).count()
            };
            let their_keys = theirs.iter().filter(|p| p.key).count();
            assert_eq!(
                keys(&ours),
                their_keys,
                "{name} track {} keyframes",
                track.number
            );
        }
    }
}

#[test]
fn a_whole_file_copy_decodes_and_keeps_every_packet() {
    let dir = mux_fixture_dir();
    let out_dir = std::path::PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("mux-out");
    std::fs::create_dir_all(&out_dir).unwrap();
    for name in clip_names() {
        let path = dir.join(name);
        let webm = name.ends_with(".webm");
        let bytes = copy_whole(
            &path,
            if webm {
                DocType::WebM
            } else {
                DocType::Matroska
            },
        );
        let out = out_dir.join(name);
        std::fs::write(&out, &bytes).unwrap();
        assert_eq!(decode_errors(&out), "", "{name}");
        assert_eq!(
            ffprobe_packets(&out).len(),
            ffprobe_packets(&path).len(),
            "{name}"
        );
        let before: f64 = probe_field(&path, "format=duration").parse().unwrap();
        let after: f64 = probe_field(&out, "format=duration").parse().unwrap();
        assert!((before - after).abs() < 0.05, "{name}: {before} vs {after}");
        let again = scan(Cursor::new(&bytes), &NEVER).unwrap();
        assert_eq!(
            again.container,
            if webm {
                Container::WebM
            } else {
                Container::Matroska
            }
        );
        assert_eq!(again.packets.len(), ffprobe_packets(&path).len());
    }
}

#[test]
fn a_keyframe_trim_starts_on_a_keyframe_and_decodes() {
    let dir = mux_fixture_dir();
    let out_dir = std::path::PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("mux-out");
    std::fs::create_dir_all(&out_dir).unwrap();
    for name in clip_names() {
        let path = dir.join(name);
        let file = scan(File::open(&path).unwrap(), &NEVER).unwrap();
        let video = file
            .tracks
            .iter()
            .find(|t| t.kind == TrackKind::Video)
            .unwrap()
            .number;
        let selected =
            window::select(&file.packets, Some(video), 1_200_000_000, 2_400_000_000).unwrap();
        assert!(
            selected.origin_ns <= 1_200_000_000 && selected.origin_ns > 0,
            "{name}"
        );
        let doc = if name.ends_with(".webm") {
            DocType::WebM
        } else {
            DocType::Matroska
        };
        let writer =
            MatroskaWriter::new(Cursor::new(Vec::new()), doc, specs_of(&file), "t").unwrap();
        let bytes = copy_packets(
            writer,
            &selected.packets,
            File::open(&path).unwrap(),
            selected.origin_ns,
            None,
            &NEVER,
        )
        .unwrap()
        .into_inner();
        let out = out_dir.join(format!("trim_{name}"));
        std::fs::write(&out, &bytes).unwrap();
        assert_eq!(decode_errors(&out), "", "{name}");
        let first_video = ffprobe_packets(&out)
            .into_iter()
            .find(|p| p.stream == 0)
            .unwrap();
        assert!(first_video.key && first_video.pts_s.abs() < 0.002, "{name}");
        let length: f64 = probe_field(&out, "format=duration").parse().unwrap();
        assert!(length > 1.0 && length < 2.4, "{name}: {length}");
    }
}

#[test]
fn subtitle_packets_keep_their_duration_in_block_groups() {
    let video = TrackSpec::video(1, "V_VP8", vec![], 64, 48);
    let mut subtitle = TrackSpec::video(2, "S_TEXT/UTF8", vec![], 1, 1);
    subtitle.kind = Kind::Subtitle;
    let mut writer = MatroskaWriter::new(
        Cursor::new(Vec::new()),
        DocType::Matroska,
        vec![video, subtitle],
        "t",
    )
    .unwrap();
    writer
        .write_packet(Packet {
            track: 1,
            pts_ns: 0,
            duration_ns: None,
            key: true,
            data: &[1, 2],
        })
        .unwrap();
    writer
        .write_packet(Packet {
            track: 2,
            pts_ns: 500_000_000,
            duration_ns: Some(1_500_000_000),
            key: true,
            data: b"hi",
        })
        .unwrap();
    let bytes = writer.finish(None).unwrap().into_inner();
    let file = scan(Cursor::new(bytes), &NEVER).unwrap();
    let text = file.packets.iter().find(|p| p.track == 2).unwrap();
    assert_eq!(
        (text.pts_ns, text.duration_ns, text.key),
        (500_000_000, Some(1_500_000_000), true)
    );
    assert_eq!(file.duration_ns, Some(2_000_000_000));
}

fn copy_with_roll(path: &std::path::Path, roll: f64) -> Vec<u8> {
    let file = scan(File::open(path).unwrap(), &NEVER).unwrap();
    let mut specs = specs_of(&file);
    for spec in specs.iter_mut().filter(|s| s.kind == Kind::Video) {
        spec.roll_degrees = roll;
    }
    let writer = MatroskaWriter::new(
        Cursor::new(Vec::new()),
        DocType::Matroska,
        specs,
        "fileid-test",
    )
    .unwrap();
    copy_packets(
        writer,
        &file.packets,
        File::open(path).unwrap(),
        0,
        file.duration_ns,
        &NEVER,
    )
    .unwrap()
    .into_inner()
}

#[test]
fn a_picture_roll_is_written_read_back_and_honoured_by_ffmpeg() {
    let source = mux_fixture_dir().join("av_h264_aac.mkv");
    let scratch = std::path::PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("roll-tests");
    std::fs::create_dir_all(&scratch).unwrap();
    for roll in [90.0, -90.0, 180.0, 0.0] {
        let bytes = copy_with_roll(&source, roll);
        let path = scratch.join(format!("roll_{}.mkv", roll as i32));
        std::fs::write(&path, &bytes).unwrap();
        let read = scan(Cursor::new(bytes), &NEVER).unwrap();
        let video = read
            .tracks
            .iter()
            .find(|t| t.kind == TrackKind::Video)
            .unwrap();
        assert_eq!(video.roll_degrees, roll);
        assert_eq!(decode_errors(&path), "", "roll {roll}");
        let probed = probe_field(&path, "stream_side_data=rotation");
        let expected = if roll == 0.0 {
            String::new()
        } else {
            format!("{}", if roll == 180.0 { -180 } else { roll as i32 })
        };
        assert_eq!(
            probed
                .lines()
                .next()
                .unwrap_or("")
                .trim_end_matches(".000000"),
            expected,
            "ffprobe rotation for roll {roll}"
        );
        let frame = Command::new("ffmpeg")
            .args(["-v", "error", "-i"])
            .arg(&path)
            .args(["-frames:v", "1", "-f", "image2pipe", "-c:v", "mjpeg", "-"])
            .output()
            .unwrap();
        let (width, height) = jpeg_size(&frame.stdout);
        let turned = roll.abs() == 90.0;
        assert_eq!(
            (width, height),
            if turned { (96, 160) } else { (160, 96) },
            "autorotated size for roll {roll}"
        );
    }
}

fn jpeg_size(data: &[u8]) -> (u32, u32) {
    let mut at = 2;
    while at + 9 < data.len() {
        assert_eq!(data[at], 0xFF);
        let marker = data[at + 1];
        let length = usize::from(u16::from_be_bytes([data[at + 2], data[at + 3]]));
        if (0xC0..=0xC3).contains(&marker) {
            let height = u32::from(u16::from_be_bytes([data[at + 5], data[at + 6]]));
            let width = u32::from(u16::from_be_bytes([data[at + 7], data[at + 8]]));
            return (width, height);
        }
        at += 2 + length;
    }
    panic!("no frame header in the JPEG");
}
