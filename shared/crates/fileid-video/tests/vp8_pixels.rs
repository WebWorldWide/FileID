//! Bit-exact comparison of the VP8 key-frame decoder with ffmpeg's decoders.
//! Fixtures come from tests/make_vp8_fixtures.sh (FILEID_VP8_FIXTURES, default under ~/FileIDDev/scratch).

use std::path::PathBuf;

use fileid_video::codec::vp8::{decode_planes, header};
use fileid_video::demux::{self, Stop};
use fileid_video::io::BoundedReader;

fn dir() -> PathBuf {
    match std::env::var_os("FILEID_VP8_FIXTURES") {
        Some(d) => PathBuf::from(d),
        None => PathBuf::from(std::env::var_os("HOME").unwrap())
            .join("FileIDDev/scratch/lab2-video/vp8fixtures"),
    }
}

#[derive(Default)]
struct Coverage {
    frames: usize,
    simple_filter: usize,
    segmentation: usize,
    multi_partition: usize,
    sharpness: usize,
}

fn compare(name: &str, cov: &mut Coverage) -> usize {
    let path = dir().join(name);
    let reference = std::fs::read(dir().join(format!("{name}.yuv"))).unwrap();
    let mut reader = BoundedReader::new(std::fs::File::open(&path).unwrap()).unwrap();
    let index = demux::index(&mut reader, Stop::Never).unwrap();
    let (w, h) = (index.track.width as usize, index.track.height as usize);
    let (cw, ch) = (w.div_ceil(2), h.div_ceil(2));
    let frame_len = w * h + 2 * cw * ch;
    let mut order: Vec<usize> = (0..index.samples.len()).collect();
    order.sort_by_key(|&i| index.samples[i].pts_ns);
    let mut shown = 0;
    let mut compared = 0;
    for i in order {
        let sample = index.samples[i];
        let data = demux::read_sample(&mut reader, &index, &sample).unwrap();
        let tag = header::parse_tag(&data).unwrap();
        if !tag.show_frame {
            continue;
        }
        let frame_no = shown;
        shown += 1;
        if !tag.key_frame {
            continue;
        }
        let planes =
            decode_planes(&data).unwrap_or_else(|e| panic!("{name} frame {frame_no}: {e}"));
        let expected = &reference[frame_no * frame_len..(frame_no + 1) * frame_len];
        let mut got = Vec::with_capacity(frame_len);
        for plane in &planes.planes {
            for y in 0..plane.height {
                got.extend_from_slice(plane.row(y));
            }
        }
        assert_eq!(got.len(), frame_len, "{name}: plane sizes");
        let wrong = got.iter().zip(expected).filter(|(a, b)| a != b).count();
        assert_eq!(
            wrong, 0,
            "{name} frame {frame_no}: {wrong} of {frame_len} bytes differ"
        );
        let hdr = header::parse_key_frame_header(&data[10..10 + tag.first_partition_size]).unwrap();
        cov.frames += 1;
        cov.simple_filter += usize::from(hdr.loop_filter.simple && hdr.loop_filter.level > 0);
        cov.segmentation += usize::from(hdr.segmentation.enabled);
        cov.multi_partition += usize::from(hdr.partition_count > 1);
        cov.sharpness += usize::from(hdr.loop_filter.sharpness > 0);
        compared += 1;
    }
    compared
}

#[test]
fn key_frames_match_ffmpeg_bit_for_bit() {
    let mut names: Vec<String> = std::fs::read_dir(dir())
        .expect("run tests/make_vp8_fixtures.sh first")
        .filter_map(|e| e.ok()?.file_name().into_string().ok())
        .filter(|n| n.ends_with(".webm"))
        .collect();
    names.sort();
    assert!(names.len() >= 20, "expected the generated fixture set");
    let mut cov = Coverage::default();
    for name in &names {
        let n = compare(name, &mut cov);
        assert!(n > 0, "{name}: no key frame compared");
        eprintln!("{name}: {n} key frames bit-exact");
    }
    eprintln!(
        "coverage: {} frames, {} simple-filter, {} segmented, {} multi-partition, {} sharpness>0",
        cov.frames, cov.simple_filter, cov.segmentation, cov.multi_partition, cov.sharpness
    );
}

fn random_dir() -> PathBuf {
    match std::env::var_os("FILEID_VP8_RANDOM") {
        Some(d) => PathBuf::from(d),
        None => PathBuf::from(std::env::var_os("HOME").unwrap())
            .join("FileIDDev/scratch/lab2-video/vp8random"),
    }
}

fn ivf_frames(bytes: &[u8]) -> Vec<&[u8]> {
    let mut frames = Vec::new();
    let mut at = 32;
    while at + 12 <= bytes.len() {
        let len = u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap()) as usize;
        frames.push(&bytes[at + 12..at + 12 + len]);
        at += 12 + len;
    }
    frames
}

#[test]
fn random_streams_with_every_header_feature_match_ffmpeg_bit_for_bit() {
    let mut names: Vec<String> = std::fs::read_dir(random_dir())
        .expect("run tests/make_vp8_random.py first")
        .filter_map(|e| e.ok()?.file_name().into_string().ok())
        .filter(|n| n.ends_with(".ivf"))
        .collect();
    names.sort();
    assert!(names.len() >= 20);
    let (mut cov, mut compared, mut skipped) = (Coverage::default(), 0, 0);
    let mut sharp_simple = 0;
    for name in &names {
        let stem = name.trim_end_matches(".ivf");
        let native = std::fs::read(random_dir().join(format!("{stem}.yuv"))).unwrap_or_default();
        let libvpx =
            std::fs::read(random_dir().join(format!("{stem}.libvpx.yuv"))).unwrap_or_default();
        let size = std::fs::read_to_string(random_dir().join(format!("{stem}.size"))).unwrap();
        let (w, h) = size.trim().split_once(',').unwrap();
        let (w, h): (usize, usize) = (w.parse().unwrap(), h.parse().unwrap());
        let frame_len = w * h + 2 * w.div_ceil(2) * h.div_ceil(2);
        let ivf = std::fs::read(random_dir().join(name)).unwrap();
        for (i, data) in ivf_frames(&ivf).into_iter().enumerate() {
            let range = i * frame_len..(i + 1) * frame_len;
            let (Some(a), Some(b)) = (native.get(range.clone()), libvpx.get(range)) else {
                skipped += 1;
                continue;
            };
            if a != b {
                skipped += 1;
                continue;
            }
            let planes = decode_planes(data).unwrap_or_else(|e| panic!("{name} frame {i}: {e}"));
            let mut got = Vec::new();
            for plane in &planes.planes {
                for y in 0..plane.height {
                    got.extend_from_slice(plane.row(y));
                }
            }
            let wrong = got.iter().zip(a).filter(|(x, y)| x != y).count();
            assert_eq!(
                wrong, 0,
                "{name} frame {i}: {wrong} of {frame_len} bytes differ"
            );
            let tag = header::parse_tag(data).unwrap();
            let hdr =
                header::parse_key_frame_header(&data[10..10 + tag.first_partition_size]).unwrap();
            cov.frames += 1;
            cov.simple_filter += usize::from(hdr.loop_filter.simple && hdr.loop_filter.level > 0);
            cov.segmentation += usize::from(hdr.segmentation.enabled);
            cov.multi_partition += usize::from(hdr.partition_count > 1);
            cov.sharpness +=
                usize::from(hdr.loop_filter.sharpness > 0 && hdr.loop_filter.level > 0);
            sharp_simple += usize::from(hdr.loop_filter.simple && hdr.loop_filter.sharpness > 0);
            compared += 1;
        }
    }
    eprintln!(
        "random: {compared} frames bit-exact, {skipped} skipped (decoders disagree or reference missing); {} simple-filter, {} segmented, {} multi-partition, {} sharpness>0, {sharp_simple} simple+sharpness",
        cov.simple_filter, cov.segmentation, cov.multi_partition, cov.sharpness
    );
    assert!(compared >= names.len() * 3);
}
