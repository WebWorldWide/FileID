//! ISO-BMFF cases built byte by byte, so every sample time and table entry is known in advance.

mod common;

use std::io::Cursor;

use common::mp4::{self, Track};
use fileid_video::demux::{self, Stop};
use fileid_video::io::BoundedReader;
use fileid_video::{Codec, Error, Index, keyframe_near};

const SECOND: i64 = 1_000_000_000;

fn index_of(bytes: Vec<u8>) -> fileid_video::Result<Index> {
    let mut reader = BoundedReader::new(Cursor::new(bytes))?;
    demux::index(&mut reader, Stop::Never)
}

fn read_all(bytes: Vec<u8>, index: &Index) -> Vec<Vec<u8>> {
    let mut reader = BoundedReader::new(Cursor::new(bytes)).unwrap();
    index
        .samples
        .iter()
        .map(|s| demux::read_sample(&mut reader, index, s).unwrap())
        .collect()
}

fn pts_seconds(index: &Index) -> Vec<i64> {
    index.samples.iter().map(|s| s.pts_ns).collect()
}

fn put(bytes: &mut [u8], at: usize, value: &[u8]) {
    bytes[at..at + value.len()].copy_from_slice(value);
}

fn find(bytes: &[u8], kind: &[u8; 4]) -> usize {
    bytes
        .windows(4)
        .position(|w| w == kind)
        .unwrap_or_else(|| panic!("no {kind:?} box"))
}

#[test]
fn synthetic_track_reports_codec_size_duration_and_sample_times() {
    let index = index_of(mp4::file(&Track::video(4))).unwrap();
    assert_eq!(index.track.codec, Codec::H264);
    assert_eq!((index.track.width, index.track.height), (320, 180));
    assert_eq!(index.track.duration_ns, Some(4 * SECOND as u64));
    assert_eq!(pts_seconds(&index), vec![0, SECOND, 2 * SECOND, 3 * SECOND]);
    assert!(index.samples.iter().all(|s| s.is_key));
}

#[test]
fn sample_offsets_read_back_the_bytes_each_sample_was_written_with() {
    let track = Track::video(5);
    let bytes = mp4::file(&track);
    let mut reader = BoundedReader::new(Cursor::new(bytes)).unwrap();
    let index = demux::index(&mut reader, Stop::Never).unwrap();
    for (sample, expected) in index.samples.iter().zip(mp4::sample_bytes(&track)) {
        let got = demux::read_sample(&mut reader, &index, sample).unwrap();
        assert_eq!(got, expected);
    }
}

#[test]
fn composition_offsets_move_presentation_time_and_keep_decode_order() {
    let mut track = Track::video(4);
    track.composition = Some(vec![0, 2000, -1000, 500]);
    let index = index_of(mp4::file(&track)).unwrap();
    assert_eq!(
        pts_seconds(&index),
        vec![0, 3 * SECOND, SECOND, 3 * SECOND + SECOND / 2]
    );
    let offsets: Vec<u64> = index.samples.iter().map(|s| s.offset).collect();
    assert!(offsets.windows(2).all(|w| w[0] < w[1]));
}

#[test]
fn leading_empty_edit_delays_every_presentation_time_by_its_length() {
    let mut track = Track::video(4);
    track.edits = vec![(1000, -1), (4000, 0)];
    let index = index_of(mp4::file(&track)).unwrap();
    assert_eq!(
        pts_seconds(&index),
        vec![SECOND, 2 * SECOND, 3 * SECOND, 4 * SECOND]
    );
    assert_eq!(index.track.duration_ns, Some(4 * SECOND as u64));
}

#[test]
fn edit_that_starts_mid_track_makes_its_media_time_zero() {
    let mut track = Track::video(4);
    track.edits = vec![(3000, 2000)];
    let index = index_of(mp4::file(&track)).unwrap();
    assert_eq!(index.samples[2].pts_ns, 0);
    assert_eq!(index.samples[3].pts_ns, SECOND);
    assert_eq!(index.track.duration_ns, Some(3 * SECOND as u64));
}

#[test]
fn two_empty_edits_with_huge_lengths_saturate_instead_of_overflowing() {
    let mut track = Track::video(3);
    track.edits = vec![(i64::MAX as u64, -1), (i64::MAX as u64, -1), (1000, 0)];
    let index = index_of(mp4::file(&track)).unwrap();
    assert_eq!(index.samples.len(), 3);
}

#[test]
fn media_time_near_i64_max_with_negative_composition_saturates_instead_of_overflowing() {
    let mut track = Track::video(2);
    track.edits = vec![(3000, i64::MAX)];
    track.composition = Some(vec![-1000, 0]);
    let index = index_of(mp4::file(&track)).unwrap();
    assert_eq!(index.samples.len(), 2);
}

#[test]
fn zero_timescale_is_read_as_one_tick_per_second() {
    let mut track = Track::video(3);
    track.timescale = 0;
    let index = index_of(mp4::file(&track)).unwrap();
    assert_eq!(index.samples[1].pts_ns, 1000 * SECOND);
}

#[test]
fn sync_table_selects_the_last_sync_sample_at_or_before_the_target() {
    let mut track = Track::video(4);
    track.sync = Some(vec![1, 3]);
    let bytes = mp4::file(&track);
    let frames = mp4::sample_bytes(&track);

    let early = keyframe_near(Cursor::new(bytes.clone()), 0.25).unwrap();
    assert_eq!(early.sample.pts_ns, 0);
    assert_eq!(early.data, frames[0]);

    let late = keyframe_near(Cursor::new(bytes), 0.5).unwrap();
    assert_eq!(late.sample.pts_ns, 2 * SECOND);
    assert_eq!(late.data, frames[2]);
}

#[test]
fn without_sync_entries_the_first_sample_is_returned_unmarked() {
    let mut track = Track::video(4);
    track.sync = Some(Vec::new());
    let picked = keyframe_near(Cursor::new(mp4::file(&track)), 0.5).unwrap();
    assert!(!picked.sample.is_key);
    assert_eq!(picked.sample.pts_ns, 0);
    assert_eq!(picked.data, mp4::sample_bytes(&track)[0]);
}

#[test]
fn zero_samples_index_cleanly_but_have_no_key_frame_to_return() {
    let track = Track::video(0);
    let bytes = mp4::file(&track);
    assert!(index_of(bytes.clone()).unwrap().samples.is_empty());
    let result = keyframe_near(Cursor::new(bytes), 0.25);
    assert!(matches!(
        result,
        Err(Error::Malformed("video track has no samples"))
    ));
}

#[test]
fn co64_chunk_offsets_index_the_same_samples_as_stco() {
    let mut track = Track::video(4);
    let bytes_stco = mp4::file(&track);
    let stco = index_of(bytes_stco.clone()).unwrap();
    track.co64 = true;
    let bytes_co64 = mp4::file(&track);
    let co64 = index_of(bytes_co64.clone()).unwrap();
    assert_eq!(pts_seconds(&stco), pts_seconds(&co64));
    assert_eq!(
        stco.samples
            .iter()
            .map(|s| (s.size, s.is_key))
            .collect::<Vec<_>>(),
        co64.samples
            .iter()
            .map(|s| (s.size, s.is_key))
            .collect::<Vec<_>>()
    );
    assert_eq!(read_all(bytes_co64, &co64), mp4::sample_bytes(&track));
    assert_eq!(read_all(bytes_stco, &stco), mp4::sample_bytes(&track));
}

#[test]
fn audio_handler_is_not_a_video_track() {
    let mut track = Track::video(2);
    track.handler = *b"soun";
    assert!(matches!(
        index_of(mp4::file(&track)),
        Err(Error::NoVideoTrack)
    ));
}

#[test]
fn media_data_cut_short_still_indexes_but_its_last_sample_cannot_be_read() {
    let track = Track::video(4);
    let mut bytes = mp4::file(&track);
    bytes.truncate(bytes.len() - 10);
    let mut reader = BoundedReader::new(Cursor::new(bytes)).unwrap();
    let index = demux::index(&mut reader, Stop::Never).unwrap();
    assert_eq!(index.samples.len(), 4);
    assert!(demux::read_sample(&mut reader, &index, &index.samples[0]).is_ok());
    assert!(matches!(
        demux::read_sample(&mut reader, &index, &index.samples[3]),
        Err(Error::Truncated)
    ));
}

#[test]
fn file_cut_inside_the_movie_box_is_truncated() {
    let bytes = mp4::file(&Track::video(4));
    let cut = find(&bytes, b"moov") + 40;
    assert!(matches!(
        index_of(bytes[..cut].to_vec()),
        Err(Error::Truncated)
    ));
}

#[test]
fn movie_box_smaller_than_its_header_is_malformed() {
    let mut bytes = mp4::file(&Track::video(4));
    let moov = find(&bytes, b"moov") - 4;
    put(&mut bytes, moov, &4u32.to_be_bytes());
    assert!(matches!(
        index_of(bytes),
        Err(Error::Malformed("box smaller than its header"))
    ));
}

#[test]
fn sample_table_box_renamed_away_is_an_incomplete_sample_table() {
    let mut bytes = mp4::file(&Track::video(4));
    let stts = find(&bytes, b"stts");
    put(&mut bytes, stts, b"free");
    assert!(matches!(
        index_of(bytes),
        Err(Error::Malformed("incomplete sample table"))
    ));
}

#[test]
fn file_with_only_a_file_type_box_has_no_movie_box() {
    let bytes = mp4::file(&Track::video(4));
    let ftyp_only = bytes[..20].to_vec();
    assert!(matches!(
        index_of(ftyp_only),
        Err(Error::Malformed("no movie box"))
    ));
}

#[test]
fn stsz_count_beyond_the_limit_is_rejected_before_allocating() {
    let mut bytes = mp4::file(&Track::video(4));
    let stsz = find(&bytes, b"stsz");
    put(&mut bytes, stsz + 12, &4_000_001u32.to_be_bytes());
    assert!(matches!(
        index_of(bytes),
        Err(Error::LimitExceeded("table entries"))
    ));
}

#[test]
fn stsz_count_larger_than_the_box_is_truncated() {
    let mut bytes = mp4::file(&Track::video(4));
    let stsz = find(&bytes, b"stsz");
    put(&mut bytes, stsz + 12, &3_000_000u32.to_be_bytes());
    assert!(matches!(index_of(bytes), Err(Error::Truncated)));
}
