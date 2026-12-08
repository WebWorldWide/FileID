//! Bit-exact comparison of the VP9 key-frame decoder with ffmpeg's native decoder.
//! Fixtures come from tests/make_vp9_fixtures.py, generated on first use.

use std::path::PathBuf;

mod common;

use fileid_video::codec::vp9::{decode_frame, decode_picture, header};
use fileid_video::demux::{self, Stop};
use fileid_video::io::BoundedReader;

fn dir() -> PathBuf {
    common::vp9_fixture_dir()
}

#[derive(Default)]
struct Coverage {
    frames: usize,
    segmentation: usize,
    lossless: usize,
    multi_tile_columns: usize,
    multi_tile_rows: usize,
    ten_bit: usize,
    sharpness: usize,
}

fn compare(name: &str, cov: &mut Coverage) -> usize {
    let path = dir().join(name);
    let reference = std::fs::read(dir().join(format!("{name}.yuv"))).unwrap();
    let mut reader = BoundedReader::new(std::fs::File::open(&path).unwrap()).unwrap();
    let index = demux::index(&mut reader, Stop::Never).unwrap();
    let (w, h) = (index.track.width as usize, index.track.height as usize);
    let (cw, ch) = (w.div_ceil(2), h.div_ceil(2));
    let bytes_per_sample = if name.starts_with("p10") { 2 } else { 1 };
    let frame_len = (w * h + 2 * cw * ch) * bytes_per_sample;
    assert_eq!(
        reference.len(),
        frame_len * index.samples.len(),
        "{name}: frame count"
    );

    let mut order: Vec<usize> = (0..index.samples.len()).collect();
    order.sort_by_key(|&i| index.samples[i].pts_ns);
    let packets: Vec<Vec<u8>> = order
        .iter()
        .map(|&i| demux::read_sample(&mut reader, &index, &index.samples[i]).unwrap())
        .collect();
    let mut compared = 0;
    for (shown, data) in packets.into_iter().enumerate() {
        if header::is_key_frame(&data) != Some(true) {
            continue;
        }
        let picture = decode_picture(&data).unwrap_or_else(|e| panic!("{name} frame {shown}: {e}"));
        let hdr = header::parse(&data).unwrap();
        let expected = &reference[shown * frame_len..(shown + 1) * frame_len];
        let mut got = Vec::with_capacity(frame_len);
        for plane in &picture.planes {
            for &sample in plane {
                if bytes_per_sample == 2 {
                    got.extend_from_slice(&sample.to_le_bytes());
                } else {
                    got.push(sample as u8);
                }
            }
        }
        assert_eq!(got.len(), expected.len(), "{name} frame {shown}: size");
        if got != expected {
            let first = got.iter().zip(expected).position(|(a, b)| a != b).unwrap();
            let wrong = got.iter().zip(expected).filter(|(a, b)| a != b).count();
            panic!(
                "{name} frame {shown}: {wrong} of {} bytes differ, first at {first} (luma is {})",
                got.len(),
                w * h * bytes_per_sample
            );
        }
        cov.frames += 1;
        cov.segmentation += usize::from(hdr.segmentation.enabled);
        cov.lossless += usize::from(hdr.lossless);
        cov.multi_tile_columns += usize::from(hdr.log2_tile_cols > 0);
        cov.multi_tile_rows += usize::from(hdr.log2_tile_rows > 0);
        cov.ten_bit += usize::from(hdr.bit_depth == 10);
        cov.sharpness += usize::from(hdr.loop_filter.sharpness > 0);
        compared += 1;
    }
    compared
}

fn fixtures() -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(dir())
        .unwrap()
        .filter_map(|e| e.ok()?.file_name().into_string().ok())
        .filter(|n| n.ends_with(".webm"))
        .collect();
    names.sort();
    assert!(!names.is_empty());
    names
}

#[test]
fn key_frames_match_ffmpeg_bit_for_bit() {
    let mut cov = Coverage::default();
    for name in fixtures() {
        let compared = compare(&name, &mut cov);
        assert!(compared > 0, "{name}: no key frame");
    }
    assert!(cov.frames >= 40, "only {} key frames compared", cov.frames);
    assert!(cov.segmentation > 0, "no segmentation");
    assert!(cov.lossless > 0, "no lossless");
    assert!(cov.multi_tile_columns > 0, "no tile columns");
    assert!(cov.multi_tile_rows > 0, "no tile rows");
    assert!(cov.ten_bit > 0, "no 10-bit");
}

fn ivf_first_frame(bytes: &[u8]) -> (&[u8], usize, usize) {
    let width = usize::from(u16::from_le_bytes([bytes[12], bytes[13]]));
    let height = usize::from(u16::from_le_bytes([bytes[14], bytes[15]]));
    let len = u32::from_le_bytes(bytes[32..36].try_into().unwrap()) as usize;
    (&bytes[44..44 + len], width, height)
}

#[test]
fn rewritten_headers_and_intra_only_frames_match_ffmpeg_and_libvpx_bit_for_bit() {
    let dir = common::vp9_mutant_dir();
    let mut names: Vec<String> = std::fs::read_dir(&dir)
        .unwrap()
        .filter_map(|e| e.ok()?.file_name().into_string().ok())
        .filter(|n| n.ends_with(".ivf"))
        .collect();
    names.sort();
    let mut failures = Vec::new();
    let (mut compared, mut intra_only, mut segmented, mut deltas) = (0, 0, 0, 0);
    for name in &names {
        let bytes = std::fs::read(dir.join(name)).unwrap();
        let expected = std::fs::read(dir.join(format!("{name}.yuv"))).unwrap();
        let (frame, w, h) = ivf_first_frame(&bytes);
        let hdr = header::parse(frame).unwrap_or_else(|e| panic!("{name}: {e}"));
        let picture = decode_frame(frame).unwrap_or_else(|e| panic!("{name}: {e}"));
        let wide = hdr.bit_depth == 10;
        assert_eq!((hdr.width as usize, hdr.height as usize), (w, h), "{name}");
        let mut got = Vec::new();
        for plane in &picture.planes {
            for &sample in plane {
                if wide {
                    got.extend_from_slice(&sample.to_le_bytes());
                } else {
                    got.push(sample as u8);
                }
            }
        }
        if got != expected {
            failures.push(name.clone());
            continue;
        }
        compared += 1;
        intra_only += usize::from(hdr.intra_only);
        segmented += usize::from(hdr.segmentation.enabled);
        deltas += usize::from(hdr.loop_filter.delta_enabled);
    }
    assert!(
        failures.is_empty(),
        "pixels differ from the reference: {failures:?}"
    );
    eprintln!(
        "{compared} rewritten streams bit-exact: {intra_only} intra-only, {segmented} segmented, {deltas} with filter deltas"
    );
    assert!(compared >= 100 && intra_only >= 5 && segmented >= 10 && deltas >= 5);
}
