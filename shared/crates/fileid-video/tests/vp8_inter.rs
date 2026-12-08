//! Bit-exact comparison of the VP8 decoder with ffmpeg on whole clips, inter frames included.
//! Real clips are compared with ffmpeg's native decoder. Random streams are compared with libvpx run
//! through ffmpeg, single-threaded without SIMD: on random bytes the native decoder's SIMD paths and
//! its handling of undefined situations (large coefficients, stale segment maps) are not stable
//! references, so the number of frames where it also agrees is only checked to be large.
//! Fixtures come from tests/make_vp8_inter.py and tests/make_vp8_random.py, generated on first use.

use std::path::PathBuf;

mod common;

use fileid_video::codec::vp8::{Decoder, header};
use fileid_video::demux::{self, Stop};
use fileid_video::io::BoundedReader;

fn dir() -> PathBuf {
    common::vp8_inter_dir()
}

struct Outcome {
    shown: usize,
    inter: usize,
    hidden: usize,
}

fn compare(name: &str) -> Outcome {
    let path = dir().join(name);
    let reference = std::fs::read(dir().join(format!("{name}.yuv"))).unwrap();
    let mut reader = BoundedReader::new(std::fs::File::open(&path).unwrap()).unwrap();
    let index = demux::index(&mut reader, Stop::Never).unwrap();
    let (w, h) = (index.track.width as usize, index.track.height as usize);
    let frame_len = w * h + 2 * w.div_ceil(2) * h.div_ceil(2);
    let mut decoder = Decoder::new();
    let mut outcome = Outcome {
        shown: 0,
        inter: 0,
        hidden: 0,
    };
    for sample in &index.samples {
        let data = demux::read_sample(&mut reader, &index, sample).unwrap();
        let tag = header::parse_tag(&data).unwrap();
        outcome.inter += usize::from(!tag.key_frame);
        let Some(planes) = decoder
            .decode(&data)
            .unwrap_or_else(|e| panic!("{name} frame {}: {e}", outcome.shown))
        else {
            outcome.hidden += 1;
            continue;
        };
        let expected = &reference[outcome.shown * frame_len..(outcome.shown + 1) * frame_len];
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
            "{name} frame {} (key: {}): {wrong} of {frame_len} bytes differ",
            outcome.shown, tag.key_frame
        );
        outcome.shown += 1;
    }
    assert_eq!(
        reference.len(),
        outcome.shown * frame_len,
        "{name}: frame count"
    );
    outcome
}

#[test]
fn whole_clips_match_ffmpeg_bit_for_bit() {
    let mut names: Vec<String> = std::fs::read_dir(dir())
        .expect("run tests/make_vp8_inter.py first")
        .filter_map(|e| e.ok()?.file_name().into_string().ok())
        .filter(|n| n.ends_with(".webm"))
        .collect();
    names.sort();
    assert!(names.len() >= 25, "expected the generated clip set");
    let (mut inter, mut hidden) = (0, 0);
    for name in &names {
        let outcome = compare(name);
        eprintln!(
            "{name}: {} frames bit-exact, {} inter, {} hidden",
            outcome.shown, outcome.inter, outcome.hidden
        );
        inter += outcome.inter;
        hidden += outcome.hidden;
    }
    assert!(inter > 500, "too few inter frames: {inter}");
    assert!(hidden > 0, "no hidden alternate-reference frames");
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

fn flatten(planes: &fileid_video::frame::Planes) -> Vec<u8> {
    let mut out = Vec::new();
    for plane in &planes.planes {
        for y in 0..plane.height {
            out.extend_from_slice(plane.row(y));
        }
    }
    out
}

#[derive(Default)]
struct Coverage {
    streams: usize,
    shown: usize,
    native_agrees: usize,
    inter: usize,
    hidden: usize,
    versions: [usize; 4],
}

fn compare_random(name: &str, cov: &mut Coverage) {
    let dir = common::vp8_random_dir();
    let stem = name.trim_end_matches(".ivf");
    let libvpx = std::fs::read(dir.join(format!("{stem}.libvpx.yuv"))).unwrap_or_default();
    let native = std::fs::read(dir.join(format!("{stem}.yuv"))).unwrap_or_default();
    let size = std::fs::read_to_string(dir.join(format!("{stem}.size"))).unwrap();
    let (w, h) = size.trim().split_once(',').unwrap();
    let (w, h): (usize, usize) = (w.parse().unwrap(), h.parse().unwrap());
    let frame_len = w * h + 2 * w.div_ceil(2) * h.div_ceil(2);
    let ivf = std::fs::read(dir.join(name)).unwrap();
    let mut decoder = Decoder::new();
    let mut shown = 0;
    for (i, data) in ivf_frames(&ivf).into_iter().enumerate() {
        let tag = header::parse_tag(data).unwrap();
        let result = decoder.decode(data);
        if !tag.show_frame {
            if result.is_err() {
                return;
            }
            cov.hidden += 1;
            continue;
        }
        let range = shown * frame_len..(shown + 1) * frame_len;
        shown += 1;
        let Some(a) = libvpx.get(range.clone()) else {
            return;
        };
        let planes = result
            .unwrap_or_else(|e| panic!("{name} frame {i}: {e}"))
            .expect("shown frame");
        let got = flatten(&planes);
        let wrong = got.iter().zip(a).filter(|(x, y)| x != y).count();
        assert_eq!(
            wrong, 0,
            "{name} frame {i} (key: {}, version {}): {wrong} of {frame_len} bytes differ",
            tag.key_frame, tag.version
        );
        cov.shown += 1;
        cov.native_agrees += usize::from(native.get(range) == Some(&got[..]));
        cov.inter += usize::from(!tag.key_frame);
        cov.versions[usize::from(tag.version)] += 1;
    }
    cov.streams += 1;
}

#[test]
fn random_inter_streams_match_ffmpeg_bit_for_bit() {
    let mut names: Vec<String> = std::fs::read_dir(common::vp8_random_dir())
        .expect("random VP8 streams missing")
        .filter_map(|e| e.ok()?.file_name().into_string().ok())
        .filter(|n| n.starts_with("inter") && n.ends_with(".ivf"))
        .collect();
    names.sort();
    assert!(names.len() >= 40);
    let mut cov = Coverage::default();
    for name in &names {
        compare_random(name, &mut cov);
    }
    eprintln!(
        "random inter: {} streams, {} frames bit-exact with libvpx ({} also with the native decoder, {} inter, {} hidden), per version {:?}",
        cov.streams, cov.shown, cov.native_agrees, cov.inter, cov.hidden, cov.versions
    );
    assert!(
        cov.streams * 10 >= names.len() * 9,
        "libvpx rejected too many streams"
    );
    assert!(cov.native_agrees * 10 >= cov.shown * 7);
    assert!(cov.inter >= names.len() * 2);
    assert!(cov.versions.iter().all(|n| *n > 0));
}
