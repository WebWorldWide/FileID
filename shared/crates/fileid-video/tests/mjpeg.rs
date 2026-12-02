mod common;

use fileid_video::codec::mjpeg;
use fileid_video::demux::{self, Stop};

const MIN_PSNR_DB: f64 = 40.0;
const NAMES: [(&str, bool); 5] = [
    ("mjpeg.mov", false),
    ("mjpeg.mkv", false),
    ("mjpeg.avi", false),
    ("mjpeg_audio.avi", false),
    ("mjpeg_odd.avi", true),
];

fn frames(name: &str) -> (fileid_video::Index, Vec<Vec<u8>>) {
    let mut reader = common::open(name);
    let index = demux::index(&mut reader, Stop::Never).unwrap();
    let data = index
        .samples
        .iter()
        .map(|s| demux::read_sample(&mut reader, &index, s).unwrap())
        .collect();
    (index, data)
}

#[test]
fn planes_match_ffmpeg_at_forty_decibels_or_better() {
    for (name, wide_chroma) in NAMES {
        let (index, data) = frames(name);
        let reference = common::read_reference_file(&format!("{name}.yuv"));
        let (w, h) = (index.track.width as usize, index.track.height as usize);
        let (cw, ch) = (w.div_ceil(2), if wide_chroma { h } else { h.div_ceil(2) });
        let frame_len = w * h + 2 * cw * ch;
        assert_eq!(
            reference.len(),
            frame_len * data.len(),
            "{name}: reference size"
        );
        for (i, jpeg) in data.iter().enumerate() {
            let planes =
                mjpeg::decode_planes(jpeg).unwrap_or_else(|e| panic!("{name} frame {i}: {e}"));
            let want = &reference[i * frame_len..(i + 1) * frame_len];
            let sizes = [(w * h, 0), (cw * ch, w * h), (cw * ch, w * h + cw * ch)];
            for (plane, (len, at)) in planes.planes.iter().zip(sizes) {
                let got = common::crop_plane(plane);
                assert_eq!(got.len(), len, "{name} frame {i} plane size");
                let db = common::psnr(&got, &want[at..at + len]);
                assert!(db >= MIN_PSNR_DB, "{name} frame {i}: {db:.2} dB");
            }
        }
    }
}

#[test]
fn rgb_frames_match_ffmpeg_conversion() {
    for (name, _) in NAMES {
        let (index, data) = frames(name);
        let reference = common::read_reference_file(&format!("{name}.rgb"));
        let frame_len = index.track.width as usize * index.track.height as usize * 3;
        let mut worst = f64::INFINITY;
        for (i, jpeg) in data.iter().enumerate() {
            let planes = mjpeg::decode_planes(jpeg).unwrap();
            let rgb = fileid_video::frame::planes_to_rgb(&planes).unwrap();
            worst = worst.min(common::psnr(
                &rgb,
                &reference[i * frame_len..(i + 1) * frame_len],
            ));
        }
        println!("{name}: worst RGB PSNR {worst:.2} dB");
        assert!(worst >= MIN_PSNR_DB, "{name}: worst RGB PSNR {worst:.2} dB");
    }
}

#[test]
fn decode_keyframe_fits_large_frames_inside_1280() {
    let planes_frame = fileid_video::Frame {
        width: 2560,
        height: 1440,
        rgb: vec![90; 2560 * 1440 * 3],
    };
    let fitted = fileid_video::frame::fit(planes_frame, 1280);
    assert_eq!((fitted.width, fitted.height), (1280, 720));
    assert_eq!(fitted.rgb.len(), 1280 * 720 * 3);
    assert!(fitted.rgb.iter().all(|v| *v == 90));
}

#[test]
fn default_huffman_tables_decode_a_frame_whose_tables_were_stripped() {
    let (_, data) = frames("mjpeg_stdhuff.avi");
    let with_tables = mjpeg::decode_planes(&data[0]).unwrap();
    let stripped = strip_huffman_tables(&data[0]);
    assert!(stripped.len() < data[0].len());
    let without = mjpeg::decode_planes(&stripped).unwrap();
    for (a, b) in with_tables.planes.iter().zip(&without.planes) {
        assert_eq!(a.data, b.data);
    }
}

fn strip_huffman_tables(jpeg: &[u8]) -> Vec<u8> {
    let mut out = jpeg[..2].to_vec();
    let mut pos = 2;
    while pos + 4 <= jpeg.len() && jpeg[pos] == 0xFF {
        let marker = jpeg[pos + 1];
        let len = usize::from(u16::from_be_bytes([jpeg[pos + 2], jpeg[pos + 3]]));
        if marker == 0xDA {
            out.extend_from_slice(&jpeg[pos..]);
            return out;
        }
        if marker != 0xC4 {
            out.extend_from_slice(&jpeg[pos..pos + 2 + len]);
        }
        pos += 2 + len;
    }
    out
}

#[test]
fn corrupt_frames_are_errors_not_panics() {
    let (_, data) = frames("mjpeg.mov");
    let mut broken = data[0].clone();
    broken.truncate(broken.len() / 2);
    assert!(mjpeg::decode_planes(&broken).is_err());
    assert!(mjpeg::decode_planes(&[0xFF, 0xD8, 0xFF, 0xD9]).is_err());
    assert!(mjpeg::decode_planes(&[]).is_err());
}

#[test]
fn keyframe_near_then_decode_keyframe_yields_rgb_for_every_container() {
    for name in ["mjpeg.mov", "mjpeg.mkv", "mjpeg.avi", "mjpeg_odd.avi"] {
        let file = std::fs::File::open(common::fixture_dir().join(name)).unwrap();
        let sample = fileid_video::keyframe_near(file, 0.25).unwrap();
        let frame = fileid_video::decode_keyframe(&sample).unwrap();
        assert_eq!(
            (frame.width, frame.height),
            (sample.track.width, sample.track.height),
            "{name}"
        );
        assert_eq!(
            frame.rgb.len(),
            frame.width as usize * frame.height as usize * 3
        );
    }
}

#[test]
fn h264_samples_are_reported_unsupported_with_their_codec() {
    let file = std::fs::File::open(common::fixture_dir().join("h264.mp4")).unwrap();
    let sample = fileid_video::keyframe_near(file, 0.25).unwrap();
    match fileid_video::decode_keyframe(&sample) {
        Err(fileid_video::Error::Unsupported { codec }) => {
            assert_eq!(codec, fileid_video::Codec::H264)
        }
        other => panic!("expected Unsupported, got {other:?}"),
    }
    assert!(!sample.track.codec_config.is_empty());
}
