//! `decode_samples` against the pixels of `decode_oriented`'s frame, for every fixture, scale and orientation.

mod common;

use common::*;
use fileid_jpeg::{Error, Limits, Orientation, decode_oriented, decode_samples};

const ORIENTATIONS: [Orientation; 8] = [
    Orientation::Upright,
    Orientation::FlipHorizontal,
    Orientation::Rotate180,
    Orientation::FlipVertical,
    Orientation::Rotate90FlipH,
    Orientation::Rotate90,
    Orientation::Rotate270FlipH,
    Orientation::Rotate270,
];

/// Grids over a `w`×`h` frame: the perceptual hash's 9×8, every edge, a repeated and unsorted set, one pixel, single
/// rows, and every pixel of a small frame.
fn grids(w: u32, h: u32) -> Vec<(Vec<u32>, Vec<u32>)> {
    let even = |n: u32, of: u32| -> Vec<u32> {
        (0..n)
            .map(|i| (((i as f32 + 0.5) * (of as f32 / n as f32)) as u32).min(of - 1))
            .collect()
    };
    let mut out = vec![
        (even(9, w), even(8, h)),
        (vec![0, w - 1], vec![0, h - 1]),
        (vec![w / 2, 0, w / 2, w - 1], vec![h - 1, h / 3, 0, h / 3]),
        (vec![w / 3], vec![h / 2]),
    ];
    // Single rows leave most MCU rows untransformed, including the ones a restart interval runs across.
    for y in (0..h).step_by((h as usize / 9).max(1)) {
        out.push((vec![0, w / 2], vec![y]));
    }
    if w * h <= 4096 {
        out.push(((0..w).collect(), (0..h).collect()));
    }
    out
}

#[test]
fn samples_are_the_turned_frames_pixels() {
    let limits = Limits::default();
    let mut checked = 0;
    for (name, data) in fixtures().into_iter().chain(repo_jpegs()) {
        for scale in SCALES {
            for o in ORIENTATIONS {
                let Ok(frame) = decode_oriented(&data, scale, &limits, o) else {
                    for (xs, ys) in grids(8, 8) {
                        assert!(
                            decode_samples(&data, scale, &limits, o, &xs, &ys).is_err(),
                            "{name} {scale:?} {o:?}"
                        );
                    }
                    continue;
                };
                let c = frame.format.channels();
                for (xs, ys) in grids(frame.width, frame.height) {
                    let got = decode_samples(&data, scale, &limits, o, &xs, &ys).unwrap();
                    assert_eq!(
                        (got.width, got.height, got.format),
                        (frame.width, frame.height, frame.format),
                        "{name} {scale:?} {o:?}"
                    );
                    let mut want = Vec::new();
                    for &y in &ys {
                        for &x in &xs {
                            want.extend_from_slice(
                                &frame.pixels[(y as usize * frame.width as usize + x as usize) * c..][..c],
                            );
                        }
                    }
                    assert!(
                        got.pixels == want,
                        "{name} {scale:?} {o:?} {xs:?} {ys:?}: samples differ"
                    );
                    checked += 1;
                }
            }
        }
    }
    assert!(checked > 400, "only {checked} grids checked");
}

#[test]
fn a_point_outside_the_turned_frame_is_an_error() {
    let (_, data) = fixtures().into_iter().find(|(n, _)| n.starts_with("w100h75")).unwrap();
    let limits = Limits::default();
    let outside = Error::Unsupported("sample outside the image");
    assert_eq!(
        decode_samples(
            &data,
            fileid_jpeg::Scale::Full,
            &limits,
            Orientation::Upright,
            &[99],
            &[74]
        )
        .unwrap()
        .pixels
        .len(),
        3
    );
    assert_eq!(
        decode_samples(
            &data,
            fileid_jpeg::Scale::Full,
            &limits,
            Orientation::Upright,
            &[100],
            &[0]
        )
        .unwrap_err(),
        outside
    );
    assert_eq!(
        decode_samples(
            &data,
            fileid_jpeg::Scale::Full,
            &limits,
            Orientation::Rotate90,
            &[0],
            &[75]
        )
        .map(|i| i.pixels.len()),
        Ok(3)
    );
    assert_eq!(
        decode_samples(
            &data,
            fileid_jpeg::Scale::Full,
            &limits,
            Orientation::Rotate90,
            &[75],
            &[0]
        )
        .unwrap_err(),
        outside
    );
    assert_eq!(
        decode_samples(
            &data,
            fileid_jpeg::Scale::Half,
            &limits,
            Orientation::Upright,
            &[50],
            &[0]
        )
        .unwrap_err(),
        outside
    );
}

#[test]
fn baseline_subsampling_and_restarts_match_full_decode_across_skipped_strips() {
    let limits = Limits::default();
    let targets = [
        "w100h75_420.jpg",
        "w100h75_420_rst.jpg",
        "w100h75_420_rstrows.jpg",
        "w100h75_gray.jpg",
        "w17h33_411.jpg",
        "w17h33_422.jpg",
        "w17h33_440.jpg",
        "w17h33_444.jpg",
        "w640h480_420.jpg",
        "w640h480_444.jpg",
    ];
    let all = fixtures();
    for target in targets {
        let (_, data) = all
            .iter()
            .find(|(name, _)| name == target)
            .unwrap_or_else(|| panic!("missing fixture {target}"));
        for scale in SCALES {
            let full = decode_oriented(data, scale, &limits, Orientation::Upright).unwrap();
            let c = full.format.channels();
            // Sample only the bottom row and an interior row so leading MCU rows (and restart intervals) are skipped.
            let xs: Vec<u32> = (0..full.width).collect();
            let ys = if full.height > 2 {
                vec![full.height / 2, full.height - 1]
            } else {
                vec![full.height - 1]
            };
            let sampled =
                decode_samples(data, scale, &limits, Orientation::Upright, &xs, &ys).unwrap();
            let mut want = Vec::new();
            for &y in &ys {
                for &x in &xs {
                    want.extend_from_slice(
                        &full.pixels[(y as usize * full.width as usize + x as usize) * c..][..c],
                    );
                }
            }
            assert_eq!(sampled.pixels, want, "{target} {scale:?}");
        }
    }
}
