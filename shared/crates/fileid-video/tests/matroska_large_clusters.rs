//! Regression: Cues at the end plus large clusters whose last 64 blocks are all delta frames.
//! A key-frame check that only looked at the tail of the index kept scanning and ran out of read budget.

use std::io::Cursor;
use std::time::Instant;

use fileid_video::demux::{self, Stop};
use fileid_video::io::BoundedReader;
use fileid_video::{Codec, keyframe_near};

const CLUSTERS: usize = 12;
const BLOCKS: usize = 100;
const BLOCK_BYTES: usize = 5000;
const FRAME_MS: u64 = 40;
const KEYS_IN_CLUSTER: [usize; 2] = [0, 30];

fn vint(n: u64) -> Vec<u8> {
    let len = (1..=8).find(|l| n < (1u64 << (7 * l)) - 1).unwrap();
    let mut v = (n | (1u64 << (7 * len))).to_be_bytes()[8 - len..].to_vec();
    v[0] |= 0;
    v
}

fn element(id: &[u8], payload: &[u8]) -> Vec<u8> {
    let mut out = id.to_vec();
    out.extend(vint(payload.len() as u64));
    out.extend(payload);
    out
}

fn uint(id: &[u8], n: u64) -> Vec<u8> {
    element(id, &n.to_be_bytes())
}

fn build() -> (Vec<u8>, u64) {
    let mut info = uint(&[0x2A, 0xD7, 0xB1], 1_000_000);
    let duration_ms = (CLUSTERS * BLOCKS) as f64 * FRAME_MS as f64;
    info.extend(element(&[0x44, 0x89], &duration_ms.to_be_bytes()));
    let info = element(&[0x15, 0x49, 0xA9, 0x66], &info);

    let mut entry = uint(&[0xD7], 1);
    entry.extend(uint(&[0x83], 1));
    entry.extend(element(&[0x86], b"V_MJPEG"));
    let mut video = uint(&[0xB0], 320);
    video.extend(uint(&[0xBA], 180));
    entry.extend(element(&[0xE0], &video));
    let tracks = element(&[0x16, 0x54, 0xAE, 0x6B], &element(&[0xAE], &entry));

    let seek_head_len = element(
        &[0x11, 0x4D, 0x9B, 0x74],
        &element(
            &[0x4D, 0xBB],
            &[
                element(&[0x53, 0xAB], &[0x1C, 0x53, 0xBB, 0x6B]),
                element(&[0x53, 0xAC], &[0; 4]),
            ]
            .concat(),
        ),
    )
    .len() as u64;

    let mut clusters = Vec::new();
    let mut cue_points = Vec::new();
    let mut pos = seek_head_len + (info.len() + tracks.len()) as u64;
    for c in 0..CLUSTERS {
        let start_ms = (c * BLOCKS) as u64 * FRAME_MS;
        let mut body = uint(&[0xE7], start_ms);
        for b in 0..BLOCKS {
            let key = KEYS_IN_CLUSTER.contains(&b);
            let mut block = vec![
                0x81,
                ((b as u64 * FRAME_MS) >> 8) as u8,
                (b as u64 * FRAME_MS) as u8,
            ];
            block.push(if key { 0x80 } else { 0 });
            block.extend(vec![(b % 251) as u8; BLOCK_BYTES]);
            body.extend(element(&[0xA3], &block));
        }
        for key_block in KEYS_IN_CLUSTER {
            let mut positions = uint(&[0xF7], 1);
            positions.extend(uint(&[0xF1], pos));
            let mut point = uint(&[0xB3], start_ms + key_block as u64 * FRAME_MS);
            point.extend(element(&[0xB7], &positions));
            cue_points.extend(element(&[0xBB], &point));
        }
        let cluster = element(&[0x1F, 0x43, 0xB6, 0x75], &body);
        pos += cluster.len() as u64;
        clusters.extend(cluster);
    }
    let cues = element(&[0x1C, 0x53, 0xBB, 0x6B], &cue_points);

    let mut seek = element(&[0x53, 0xAB], &[0x1C, 0x53, 0xBB, 0x6B]);
    seek.extend(element(&[0x53, 0xAC], &(pos as u32).to_be_bytes()));
    let seek_head = element(&[0x11, 0x4D, 0x9B, 0x74], &element(&[0x4D, 0xBB], &seek));
    assert_eq!(seek_head.len() as u64, seek_head_len);

    let mut segment = seek_head;
    segment.extend(info);
    segment.extend(tracks);
    segment.extend(clusters);
    segment.extend(cues);

    let mut file = element(
        &[0x1A, 0x45, 0xDF, 0xA3],
        &element(&[0x42, 0x82], b"matroska"),
    );
    file.extend(element(&[0x18, 0x53, 0x80, 0x67], &segment));
    let total = file.len() as u64;
    (file, total)
}

#[test]
fn cues_at_the_end_with_large_clusters_stay_inside_the_read_budget() {
    let (file, total) = build();
    let budget = total / 4;
    for fraction in [0.0, 0.25, 0.5, 0.9] {
        let mut reader = BoundedReader::with_budget(
            Cursor::new(file.clone()),
            budget,
            Instant::now() + fileid_video::limits::DEADLINE,
        )
        .unwrap();
        let index = demux::index(&mut reader, Stop::AtFraction(fraction))
            .unwrap_or_else(|e| panic!("fraction {fraction}: {e}"));
        let target = (CLUSTERS * BLOCKS) as f64 * FRAME_MS as f64 * 1e6 * fraction;
        assert!(
            index
                .samples
                .iter()
                .any(|s| s.is_key && s.pts_ns as f64 >= target),
            "fraction {fraction}: no key frame at or after the target"
        );
    }
}

#[test]
fn keyframe_near_picks_the_last_key_frame_before_the_target() {
    let (file, _) = build();
    let total_ms = (CLUSTERS * BLOCKS) as u64 * FRAME_MS;
    for fraction in [0.0, 0.25, 0.5, 0.9] {
        let picked = keyframe_near(Cursor::new(file.clone()), fraction).unwrap();
        assert_eq!(picked.track.codec, Codec::Mjpeg);
        let target_ms = (total_ms as f64 * fraction) as u64;
        let expected = (0..CLUSTERS * BLOCKS)
            .map(|i| (i, i as u64 * FRAME_MS))
            .filter(|(i, ms)| KEYS_IN_CLUSTER.contains(&(i % BLOCKS)) && *ms <= target_ms)
            .map(|(_, ms)| ms)
            .max()
            .unwrap();
        assert_eq!(
            picked.sample.pts_ns,
            expected as i64 * 1_000_000,
            "fraction {fraction}"
        );
        assert_eq!(picked.data.len(), BLOCK_BYTES);
    }
}

fn synthetic_mkv_with_unreadable_cluster(
    duration_ms: Option<f64>,
    has_audio: bool,
    roll_degrees: Option<f64>,
    unknown_cluster_size: bool,
) -> Vec<u8> {
    let mut info = uint(&[0x2A, 0xD7, 0xB1], 1_000_000);
    if let Some(ms) = duration_ms {
        info.extend(element(&[0x44, 0x89], &ms.to_be_bytes()));
    }
    let info = element(&[0x15, 0x49, 0xA9, 0x66], &info);

    let mut video_entry = uint(&[0xD7], 1);
    video_entry.extend(uint(&[0x83], 1));
    video_entry.extend(element(&[0x86], b"V_MPEGH/ISO/HEVC"));
    let mut video = uint(&[0xB0], 3840);
    video.extend(uint(&[0xBA], 2160));
    if let Some(roll) = roll_degrees {
        let proj = element(&[0x76, 0x75], &roll.to_be_bytes());
        video.extend(element(&[0x76, 0x70], &proj));
    }
    video_entry.extend(element(&[0xE0], &video));
    let mut track_entries = element(&[0xAE], &video_entry);

    if has_audio {
        let mut audio_entry = uint(&[0xD7], 2);
        audio_entry.extend(uint(&[0x83], 2));
        audio_entry.extend(element(&[0x86], b"A_OPUS"));
        track_entries.extend(element(&[0xAE], &audio_entry));
    }
    let tracks = element(&[0x16, 0x54, 0xAE, 0x6B], &track_entries);

    let mut segment = info;
    segment.extend(tracks);
    // Append a Cluster header claiming either unknown size or 28 GiB, followed by truncated garbage.
    segment.extend(&[0x1F, 0x43, 0xB6, 0x75]);
    if unknown_cluster_size {
        segment.extend(&[0x01, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF]);
    } else {
        segment.extend(vint(28u64 << 30));
    }
    segment.extend(&[0xDE, 0xAD, 0xBE, 0xEF]);

    let mut file = element(
        &[0x1A, 0x45, 0xDF, 0xA3],
        &element(&[0x42, 0x82], b"matroska"),
    );
    // Unknown-size Segment so the declared 28 GiB cluster does not need to exist in the buffer.
    file.extend(&[
        0x18, 0x53, 0x80, 0x67, 0x01, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF,
    ]);
    file.extend(segment);
    file
}

#[test]
fn matroska_header_probe_stops_at_first_cluster_and_reports_audio_and_roll() {
    let with_audio =
        synthetic_mkv_with_unreadable_cluster(Some(7_200_000.0), true, Some(-90.0), false);
    let header =
        fileid_video::demux::matroska::probe_headers(Cursor::new(with_audio.clone())).unwrap();
    assert_eq!(header.container, fileid_video::Container::Matroska);
    assert_eq!(header.track.codec, Codec::Hevc);
    assert_eq!((header.track.width, header.track.height), (3840, 2160));
    assert_eq!(header.track.duration_ns, Some(7_200_000_000_000));
    assert_eq!(header.roll_degrees, -90.0);
    assert!(header.has_audio);

    // fileid_video::probe also stops at headers when Info has Duration.
    let probed = fileid_video::probe(Cursor::new(with_audio)).unwrap();
    assert_eq!(probed.track.codec, Codec::Hevc);
    assert_eq!((probed.track.width, probed.track.height), (3840, 2160));
    assert_eq!(probed.track.duration_ns, Some(7_200_000_000_000));

    let silent_unknown_cluster =
        synthetic_mkv_with_unreadable_cluster(Some(123_456.0), false, None, true);
    let header =
        fileid_video::demux::matroska::probe_headers(Cursor::new(silent_unknown_cluster)).unwrap();
    assert_eq!(header.track.duration_ns, Some(123_456_000_000));
    assert_eq!(header.roll_degrees, 0.0);
    assert!(!header.has_audio);

    let no_duration = synthetic_mkv_with_unreadable_cluster(None, true, None, true);
    let header = fileid_video::demux::matroska::probe_headers(Cursor::new(no_duration)).unwrap();
    assert_eq!(header.track.duration_ns, None);
    assert!(header.has_audio);
}
