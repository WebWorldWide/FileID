//! AVI cases built byte by byte: the `movi` scan, `idx1` and OpenDML indexes, and malformed headers.

mod common;

use std::io::Cursor;

use common::avi::{self, Frame, Stream, bitmap_header, stream_header};
use fileid_video::demux::{self, Stop};
use fileid_video::io::BoundedReader;
use fileid_video::{Codec, Error, Index, keyframe_near};

const SECOND: i64 = 1_000_000_000;

fn index_of(bytes: Vec<u8>) -> fileid_video::Result<Index> {
    let mut reader = BoundedReader::new(Cursor::new(bytes))?;
    demux::index(&mut reader, Stop::Never)
}

fn keys(index: &Index) -> Vec<bool> {
    index.samples.iter().map(|s| s.is_key).collect()
}

fn read_all(bytes: Vec<u8>, index: &Index) -> Vec<Vec<u8>> {
    let mut reader = BoundedReader::new(Cursor::new(bytes)).unwrap();
    index
        .samples
        .iter()
        .map(|s| demux::read_sample(&mut reader, index, s).unwrap())
        .collect()
}

fn frames(keys: &[bool]) -> Vec<Frame> {
    keys.iter()
        .enumerate()
        .map(|(i, &key)| Frame::video(vec![i as u8 + 1; 3 + i], key))
        .collect()
}

fn h264() -> Stream {
    Stream::video(b"H264", 320, 180)
}

#[test]
fn movi_scan_reads_each_video_chunk_in_order_without_an_index() {
    let data = vec![vec![1, 2, 3], vec![4, 5], vec![6, 7, 8, 9]];
    let chunks: Vec<Frame> = data.iter().map(|d| Frame::video(d.clone(), true)).collect();
    let bytes = avi::file(&[Stream::video(b"MJPG", 64, 48)], &chunks, false);
    let index = index_of(bytes.clone()).unwrap();
    assert_eq!(index.track.codec, Codec::Mjpeg);
    assert_eq!(
        index.samples.iter().map(|s| s.size).collect::<Vec<_>>(),
        vec![3, 2, 4]
    );
    assert_eq!(read_all(bytes, &index), data);
    assert_eq!(
        index.samples.iter().map(|s| s.pts_ns).collect::<Vec<_>>(),
        vec![0, SECOND, 2 * SECOND]
    );
}

#[test]
fn movi_scan_marks_only_the_first_chunk_as_key_for_non_mjpeg_video() {
    let bytes = avi::file(&[h264()], &frames(&[true, true, true]), false);
    let index = index_of(bytes).unwrap();
    assert_eq!(keys(&index), vec![true, false, false]);
}

#[test]
fn idx1_keyframe_flags_come_from_the_index_and_bytes_read_back() {
    let chunks = frames(&[true, false, true]);
    let bytes = avi::file(&[h264()], &chunks, true);
    let index = index_of(bytes.clone()).unwrap();
    assert_eq!(keys(&index), vec![true, false, true]);
    let expected: Vec<Vec<u8>> = chunks.into_iter().map(|f| f.data).collect();
    assert_eq!(read_all(bytes, &index), expected);
}

#[test]
fn keyframe_near_on_an_indexed_avi_picks_the_key_frame_before_the_target() {
    let chunks = frames(&[true, false, true, false]);
    let bytes = avi::file(&[h264()], &chunks, true);
    let picked = keyframe_near(Cursor::new(bytes), 0.5).unwrap();
    assert_eq!(picked.sample.pts_ns, 2 * SECOND);
    assert_eq!(picked.data, chunks[2].data);
}

#[test]
fn video_on_stream_ten_is_found_by_its_decimal_chunk_id() {
    let mut streams: Vec<Stream> = (0..10).map(|_| Stream::audio()).collect();
    streams.push(h264());
    let chunks: Vec<Frame> = frames(&[true, false])
        .into_iter()
        .map(|mut f| {
            f.id = *b"10dc";
            f
        })
        .collect();
    let index = index_of(avi::file(&streams, &chunks, false)).unwrap();
    assert_eq!(index.track.track_id, 10);
    assert_eq!(index.samples.len(), 2);
}

#[test]
fn strh_shorter_than_its_handler_field_is_an_error_not_a_panic() {
    let video = Stream {
        strh: b"vids".to_vec(),
        strf: bitmap_header(b"H264", 64, 48),
    };
    assert!(index_of(avi::file(&[video], &frames(&[true]), false)).is_err());
}

#[test]
fn negative_height_is_read_as_a_top_down_bitmap_of_the_same_size() {
    let index = index_of(avi::file(
        &[Stream::video(b"H264", 320, -180)],
        &frames(&[true]),
        false,
    ))
    .unwrap();
    assert_eq!((index.track.width, index.track.height), (320, 180));
}

#[test]
fn zero_rate_and_scale_are_read_as_one_tick_per_second() {
    let video = Stream {
        strh: stream_header(b"vids", b"H264", 0, 0, 0),
        strf: bitmap_header(b"H264", 64, 48),
    };
    let index = index_of(avi::file(&[video], &frames(&[true, true, true]), false)).unwrap();
    assert_eq!(
        index.samples.iter().map(|s| s.pts_ns).collect::<Vec<_>>(),
        vec![0, SECOND, 2 * SECOND]
    );
}

#[test]
fn huge_stream_length_and_scale_do_not_overflow_the_duration() {
    let video = Stream {
        strh: stream_header(b"vids", b"H264", u32::MAX, 1, u32::MAX),
        strf: bitmap_header(b"H264", 64, 48),
    };
    let index = index_of(avi::file(&[video], &frames(&[true]), false)).unwrap();
    assert!(index.track.duration_ns.is_some());
}

#[test]
fn opendml_index_yields_every_frame_at_its_offset() {
    let chunks = frames(&[true, false, true]);
    let bytes = avi::opendml_file(&h264(), &chunks, None);
    let index = index_of(bytes.clone()).unwrap();
    assert_eq!(keys(&index), vec![true, false, true]);
    let expected: Vec<Vec<u8>> = chunks.into_iter().map(|f| f.data).collect();
    assert_eq!(read_all(bytes, &index), expected);
}

#[test]
fn opendml_base_offset_near_u64_max_is_an_error_not_a_panic() {
    let bytes = avi::opendml_file(&h264(), &frames(&[true, true]), Some(u64::MAX - 4));
    assert!(index_of(bytes).is_err());
}

#[test]
fn header_list_without_a_video_stream_has_no_video_track() {
    let bytes = avi::file(&[Stream::audio()], &[], false);
    assert!(matches!(index_of(bytes), Err(Error::NoVideoTrack)));
}

#[test]
fn file_with_no_header_stream_has_no_video_track() {
    assert!(matches!(
        index_of(avi::file(&[], &[], false)),
        Err(Error::NoVideoTrack)
    ));
}

#[test]
fn video_header_without_any_media_list_is_malformed() {
    assert!(matches!(
        index_of(avi::header_only(&[h264()])),
        Err(Error::Malformed("no media data list"))
    ));
}

#[test]
fn riff_file_that_is_not_avi_is_an_unknown_container() {
    let mut bytes = b"RIFF".to_vec();
    bytes.extend_from_slice(&12u32.to_le_bytes());
    bytes.extend_from_slice(b"WAVEfmt ");
    assert!(matches!(index_of(bytes), Err(Error::UnknownContainer)));
}
