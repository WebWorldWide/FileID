//! Inputs that are not video, or are broken in one place, must come back as errors and never panic.

mod common;

use std::io::Cursor;

use common::jpeg::FLAT_16X16;
use common::mp4::{self, Track};
use fileid_video::codec::mjpeg;
use fileid_video::codec::vp8::header::{parse_dimensions, parse_tag};
use fileid_video::demux::{self, Stop};
use fileid_video::io::BoundedReader;
use fileid_video::{Codec, Container, Error, Index, KeyframeSample, SampleRef, VideoTrack};

fn index_of(bytes: &[u8]) -> fileid_video::Result<Index> {
    let mut reader = BoundedReader::new(Cursor::new(bytes.to_vec()))?;
    demux::index(&mut reader, Stop::Never)
}

fn xorshift_bytes(len: usize, mut state: u64) -> Vec<u8> {
    (0..len)
        .map(|_| {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            state as u8
        })
        .collect()
}

#[test]
fn empty_input_is_an_unknown_container() {
    assert!(matches!(index_of(&[]), Err(Error::UnknownContainer)));
}

#[test]
fn random_bytes_are_an_unknown_container() {
    let noise = xorshift_bytes(64 * 1024, 0x2545_F491_4F6C_DD1D);
    assert!(matches!(index_of(&noise), Err(Error::UnknownContainer)));
}

#[test]
fn every_prefix_of_an_mp4_is_indexed_only_once_the_movie_box_is_complete() {
    let bytes = mp4::file(&Track::video(4));
    let moov = bytes.windows(4).position(|w| w == b"moov").unwrap() - 4;
    let moov_len = u32::from_be_bytes(bytes[moov..moov + 4].try_into().unwrap()) as usize;
    for cut in 0..=bytes.len() {
        let result = index_of(&bytes[..cut]);
        if cut < moov + moov_len {
            assert!(result.is_err(), "prefix of {cut} bytes indexed");
        } else {
            assert!(result.is_ok(), "prefix of {cut} bytes failed: {result:?}");
        }
    }
}

#[test]
fn ebml_magic_alone_is_truncated() {
    assert!(matches!(
        index_of(&[0x1A, 0x45, 0xDF, 0xA3]),
        Err(Error::Truncated)
    ));
}

#[test]
fn ebml_header_with_no_segment_after_it_is_truncated() {
    assert!(matches!(
        index_of(&[0x1A, 0x45, 0xDF, 0xA3, 0x80]),
        Err(Error::Truncated)
    ));
}

#[test]
fn ebml_element_with_an_all_zero_id_is_malformed() {
    let bytes = [0x1A, 0x45, 0xDF, 0xA3, 0x80, 0, 0, 0, 0, 0];
    assert!(matches!(
        index_of(&bytes),
        Err(Error::Malformed("invalid element id"))
    ));
}

#[test]
fn avi_list_claiming_more_bytes_than_the_file_is_truncated() {
    let mut bytes = b"RIFF".to_vec();
    bytes.extend_from_slice(&0x100u32.to_le_bytes());
    bytes.extend_from_slice(b"AVI LIST");
    bytes.extend_from_slice(&0xFFFFu32.to_le_bytes());
    bytes.extend_from_slice(b"hdrl");
    assert!(matches!(index_of(&bytes), Err(Error::Truncated)));
}

#[test]
fn isobmff_box_whose_large_size_is_below_its_header_is_malformed() {
    let mut bytes = 1u32.to_be_bytes().to_vec();
    bytes.extend_from_slice(b"ftyp");
    bytes.extend_from_slice(&8u64.to_be_bytes());
    assert!(matches!(
        index_of(&bytes),
        Err(Error::Malformed("box smaller than its header"))
    ));
}

#[test]
fn isobmff_box_claiming_a_size_past_the_file_leaves_no_movie_box() {
    let mut bytes = 0xFFFF_FFFFu32.to_be_bytes().to_vec();
    bytes.extend_from_slice(b"ftypisom");
    assert!(matches!(
        index_of(&bytes),
        Err(Error::Malformed("no movie box"))
    ));
}

#[test]
fn transport_stream_packets_without_sync_bytes_are_an_unknown_container() {
    let bytes = vec![0x48u8; 188 * 4];
    assert!(matches!(index_of(&bytes), Err(Error::UnknownContainer)));
}

fn sample_of(codec: Codec, data: Vec<u8>) -> KeyframeSample {
    KeyframeSample {
        container: Container::Matroska,
        track: VideoTrack {
            codec,
            width: 16,
            height: 16,
            duration_ns: None,
            codec_config: Vec::new(),
            track_id: 1,
        },
        sample: SampleRef {
            offset: 0,
            size: data.len() as u32,
            pts_ns: 0,
            is_key: true,
        },
        data,
    }
}

#[test]
fn every_codec_without_an_in_process_decoder_reports_itself_as_unsupported() {
    let codecs = [
        Codec::H264,
        Codec::Hevc,
        Codec::Vp9,
        Codec::Av1,
        Codec::Mpeg4,
        Codec::Other(*b"WMV3"),
    ];
    for codec in codecs {
        let sample = sample_of(codec, vec![0x12, 0x34, 0x56]);
        match fileid_video::decode_keyframe(&sample) {
            Err(Error::Unsupported { codec: got }) => assert_eq!(got, codec),
            other => panic!("{codec:?}: expected Unsupported, got {other:?}"),
        }
    }
}

#[test]
fn damaged_vp8_samples_are_errors_not_panics() {
    for data in [
        vec![],
        vec![0x10],
        vec![0x10, 0x02, 0x00],
        vec![0; 64],
        vec![0xFF; 64],
    ] {
        let sample = sample_of(Codec::Vp8, data);
        assert!(fileid_video::decode_keyframe(&sample).is_err());
    }
}

#[test]
fn an_empty_mjpeg_sample_is_malformed_not_a_panic() {
    let sample = sample_of(Codec::Mjpeg, Vec::new());
    assert!(matches!(
        fileid_video::decode_keyframe(&sample),
        Err(Error::Malformed(_))
    ));
}

#[test]
fn every_prefix_of_a_jpeg_before_its_scan_is_an_error() {
    let scan_marker = FLAT_16X16
        .windows(2)
        .position(|w| w == [0xFF, 0xDA])
        .unwrap();
    for cut in 0..FLAT_16X16.len() {
        let result = mjpeg::decode_planes(&FLAT_16X16[..cut]);
        if cut <= scan_marker {
            assert!(result.is_err(), "prefix of {cut} bytes decoded");
        }
    }
}

#[test]
fn jpeg_with_a_missing_start_marker_is_malformed() {
    let mut bytes = FLAT_16X16.to_vec();
    bytes[0] = 0x00;
    assert!(matches!(
        mjpeg::decode_planes(&bytes),
        Err(Error::Malformed(_))
    ));
}

#[test]
fn vp8_frame_tag_needs_three_bytes() {
    assert!(matches!(parse_tag(&[0x10, 0x02]), Err(Error::Truncated)));
}

#[test]
fn vp8_key_frame_without_the_start_code_is_malformed() {
    let bytes = [
        0x10, 0x02, 0x00, 0x00, 0x00, 0x00, 0x00, 0x40, 0x00, 0x30, 0x00,
    ];
    assert!(matches!(parse_dimensions(&bytes), Err(Error::Malformed(_))));
}

#[test]
fn vp8_zero_width_is_malformed() {
    let bytes = [0x10, 0x02, 0x00, 0x9D, 0x01, 0x2A, 0x00, 0x00, 0xB4, 0x00];
    assert!(matches!(
        parse_dimensions(&bytes),
        Err(Error::Malformed("zero frame dimension"))
    ));
}

#[test]
fn vp8_frame_above_the_pixel_budget_is_refused() {
    let bytes = [0x10, 0x02, 0x00, 0x9D, 0x01, 0x2A, 0xFF, 0x3F, 0xFF, 0x3F];
    assert!(matches!(
        parse_dimensions(&bytes),
        Err(Error::LimitExceeded("frame dimensions"))
    ));
}
