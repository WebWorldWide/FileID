//! Boundary values of the public helpers, and fixture-wide checks of the key-frame picks.

mod common;

use std::fs::File;
use std::io::Cursor;

use fileid_video::bits::{BitReader, strip_emulation_prevention};
use fileid_video::demux::{self, Stop, sniff};
use fileid_video::frame::fit;
use fileid_video::io::BoundedReader;
use fileid_video::limits::{check_dimensions, check_table};
use fileid_video::seek::pick_keyframe;
use fileid_video::{Container, Error, Frame, SampleRef, keyframe_near, probe};

const VIDEO_EXTENSIONS: [&str; 7] = ["mp4", "mov", "mkv", "webm", "avi", "ts", "mpg"];

fn open_fixture(name: &str) -> File {
    File::open(common::fixture_dir().join(name)).unwrap()
}

fn sample(pts_ms: i64, is_key: bool) -> SampleRef {
    SampleRef {
        offset: 0,
        size: 1,
        pts_ns: pts_ms * 1_000_000,
        is_key,
    }
}

#[test]
fn dimension_limits_are_inclusive_at_16384_and_64_mebipixels() {
    assert!(check_dimensions(16_384, 4_096).is_ok());
    assert!(check_dimensions(1, 16_384).is_ok());
    assert!(matches!(
        check_dimensions(16_384, 4_097),
        Err(Error::LimitExceeded(_))
    ));
    assert!(matches!(
        check_dimensions(16_385, 1),
        Err(Error::LimitExceeded(_))
    ));
}

#[test]
fn zero_dimensions_are_malformed_rather_than_limited() {
    assert!(matches!(
        check_dimensions(0, 720),
        Err(Error::Malformed("zero frame dimension"))
    ));
    assert!(matches!(
        check_dimensions(1280, 0),
        Err(Error::Malformed("zero frame dimension"))
    ));
}

#[test]
fn table_entry_limit_is_four_million() {
    assert_eq!(check_table(4_000_000).unwrap(), 4_000_000);
    assert!(matches!(
        check_table(4_000_001),
        Err(Error::LimitExceeded("table entries"))
    ));
}

#[test]
fn sniff_recognises_each_container_from_its_first_bytes() {
    assert_eq!(sniff(b"\x1A\x45\xDF\xA3\x80"), Some(Container::Matroska));
    assert_eq!(sniff(b"RIFF\0\0\0\0AVI "), Some(Container::Avi));
    assert_eq!(sniff(b"\0\0\0\x18ftypmp42"), Some(Container::IsoBmff));
    assert_eq!(sniff(b"\0\0\0\x08free"), Some(Container::IsoBmff));
}

#[test]
fn sniff_needs_a_full_box_type_or_riff_form_type() {
    assert_eq!(sniff(b"RIFF\0\0\0\0WAVE"), None);
    assert_eq!(sniff(b"\0\0\0\x08fre"), None);
    assert_eq!(sniff(&[]), None);
}

#[test]
fn fit_leaves_a_frame_within_the_limit_untouched() {
    let frame = Frame {
        width: 4,
        height: 2,
        rgb: (0..24).collect(),
    };
    let fitted = fit(frame.clone(), 4);
    assert_eq!((fitted.width, fitted.height), (4, 2));
    assert_eq!(fitted.rgb, frame.rgb);
}

#[test]
fn fit_averages_each_block_with_rounding_to_nearest() {
    let frame = Frame {
        width: 2,
        height: 2,
        rgb: vec![0, 0, 0, 255, 255, 255, 0, 0, 0, 255, 255, 255],
    };
    let fitted = fit(frame, 1);
    assert_eq!((fitted.width, fitted.height), (1, 1));
    assert_eq!(fitted.rgb, vec![128, 128, 128]);
}

#[test]
fn fit_never_returns_a_zero_sized_side() {
    let frame = Frame {
        width: 1,
        height: 1000,
        rgb: vec![7; 3000],
    };
    let fitted = fit(frame, 10);
    assert_eq!((fitted.width, fitted.height), (1, 10));
    assert!(fitted.rgb.iter().all(|v| *v == 7));
}

#[test]
fn keyframe_pick_takes_a_key_frame_that_sits_exactly_on_the_target() {
    let samples = [
        sample(0, true),
        sample(10, false),
        sample(20, true),
        sample(30, false),
    ];
    assert_eq!(pick_keyframe(&samples, 20_000_000), Some(2));
}

#[test]
fn keyframe_pick_keeps_the_earlier_sample_when_key_times_tie() {
    let samples = [
        sample(0, false),
        sample(10, true),
        sample(5, false),
        sample(10, true),
    ];
    assert_eq!(pick_keyframe(&samples, 10_000_000), Some(1));
}

#[test]
fn keyframe_pick_with_a_negative_target_falls_back_to_the_earliest_key() {
    let samples = [sample(50, true), sample(60, true)];
    assert_eq!(pick_keyframe(&samples, -5_000_000), Some(0));
}

#[test]
fn bit_reader_decodes_consecutive_exp_golomb_codes() {
    let mut r = BitReader::new(&[0xA6, 0x40]);
    let values: Vec<u32> = (0..4).map(|_| r.ue().unwrap()).collect();
    assert_eq!(values, vec![0, 1, 2, 3]);
}

#[test]
fn signed_exp_golomb_maps_odd_codes_positive_and_even_codes_negative() {
    let mut r = BitReader::new(&[0b0100_1100]);
    assert_eq!(r.se().unwrap(), 1);
    assert_eq!(r.se().unwrap(), -1);
}

#[test]
fn bit_reads_wider_than_32_bits_are_malformed() {
    let mut r = BitReader::new(&[0xFF; 8]);
    assert!(matches!(r.bits(33), Err(Error::Malformed(_))));
}

#[test]
fn exp_golomb_with_more_than_31_leading_zeros_is_malformed() {
    let mut r = BitReader::new(&[0, 0, 0, 0, 0x80]);
    assert!(matches!(r.ue(), Err(Error::Malformed(_))));
}

#[test]
fn emulation_prevention_is_removed_even_at_the_end_of_the_unit() {
    assert_eq!(
        strip_emulation_prevention(&[0x11, 0, 0, 3]),
        vec![0x11, 0, 0]
    );
}

#[test]
fn bounded_reads_match_the_source_across_window_and_direct_paths() {
    let pattern: Vec<u8> = (0..100_000u32).map(|i| (i * 31 % 251) as u8).collect();
    let mut r = BoundedReader::new(Cursor::new(pattern.clone())).unwrap();
    let reads = [
        (0u64, 1usize),
        (4095, 2),
        (16_380, 20),
        (4_000, 4_096),
        (4_000, 4_097),
        (50_000, 30_000),
        (99_999, 1),
    ];
    for (offset, len) in reads {
        let got = r.read_vec_at(offset, len as u64).unwrap();
        assert_eq!(
            got,
            pattern[offset as usize..offset as usize + len],
            "read {offset}+{len}"
        );
    }
}

#[test]
fn bounded_read_one_byte_past_the_end_is_truncated_and_empty_read_at_the_end_is_fine() {
    let mut r = BoundedReader::new(Cursor::new(vec![9u8; 100])).unwrap();
    assert!(matches!(r.read_vec_at(99, 2), Err(Error::Truncated)));
    let mut none = [];
    assert!(r.read_exact_at(100, &mut none).is_ok());
}

#[test]
fn probe_and_full_index_agree_on_the_track_of_every_fixture() {
    for name in common::fixtures_with_extension(&VIDEO_EXTENSIONS) {
        let from_probe = probe(open_fixture(&name)).unwrap();
        let mut reader = BoundedReader::new(open_fixture(&name)).unwrap();
        let index = demux::index(&mut reader, Stop::Never).unwrap();
        let (p, i) = (&from_probe.track, &index.track);
        assert_eq!(
            (p.codec, p.width, p.height),
            (i.codec, i.width, i.height),
            "{name}"
        );
        assert_eq!(p.duration_ns.is_some(), i.duration_ns.is_some(), "{name}");
        if let (Some(a), Some(b)) = (p.duration_ns, i.duration_ns) {
            assert!(a.abs_diff(b) <= 1_000, "{name}: durations {a} vs {b}");
        }
        assert_eq!(from_probe.container, index.container, "{name}");
    }
}

#[test]
fn fractions_outside_zero_to_one_are_clamped_to_the_ends() {
    let start = keyframe_near(open_fixture("h264.mp4"), 0.0).unwrap();
    let below = keyframe_near(open_fixture("h264.mp4"), -1.0).unwrap();
    assert_eq!(below.sample, start.sample);
    let end = keyframe_near(open_fixture("h264.mp4"), 1.0).unwrap();
    let above = keyframe_near(open_fixture("h264.mp4"), 2.5).unwrap();
    assert_eq!(above.sample, end.sample);
}

#[test]
fn a_nan_fraction_reads_the_first_key_frame() {
    let nan = keyframe_near(open_fixture("h264.mp4"), f64::NAN).unwrap();
    let start = keyframe_near(open_fixture("h264.mp4"), 0.0).unwrap();
    assert_eq!(nan.sample, start.sample);
}

#[test]
fn fraction_zero_and_one_pick_the_first_and_last_key_frames_ffprobe_lists() {
    for name in common::fixtures_with_extension(&VIDEO_EXTENSIONS) {
        let want = common::reference(&name);
        let keys: Vec<_> = want.packets.iter().filter(|p| p.key).collect();
        let first = keys.first().unwrap();
        let last = keys.last().unwrap();

        let start =
            keyframe_near(open_fixture(&name), 0.0).unwrap_or_else(|e| panic!("{name}: {e}"));
        assert_eq!(start.sample.size, first.size, "{name}: first key size");
        assert!(
            (start.sample.pts_ns as f64 / 1e9 - first.pts_s).abs() < 2e-6,
            "{name}: first key pts {} vs {}",
            start.sample.pts_ns,
            first.pts_s
        );

        let end = keyframe_near(open_fixture(&name), 1.0).unwrap();
        assert!(
            (end.sample.pts_ns as f64 / 1e9 - last.pts_s).abs() < 2e-6,
            "{name}: last key pts {} vs {}",
            end.sample.pts_ns,
            last.pts_s
        );
    }
}
