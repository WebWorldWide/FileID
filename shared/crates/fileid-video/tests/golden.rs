//! Values that ffmpeg 9.1 produces for the same input, pinned so a change in our output shows up.

mod common;

use common::jpeg::FLAT_16X16;
use fileid_video::codec::mjpeg;
use fileid_video::frame::{Plane, Planes, planes_to_rgb};

/// (Y, Cb, Cr) and the RGB that `ffmpeg -pix_fmt yuvj444p -> rgb24` gives for it.
const FFMPEG_YUV_TO_RGB: [((u8, u8, u8), [u8; 3]); 12] = [
    ((0, 128, 128), [0, 0, 0]),
    ((16, 128, 128), [16, 16, 16]),
    ((235, 128, 128), [235, 235, 235]),
    ((81, 90, 240), [238, 14, 14]),
    ((145, 54, 34), [13, 238, 14]),
    ((41, 240, 110), [16, 15, 239]),
    ((210, 16, 146), [235, 236, 12]),
    ((0, 0, 0), [0, 135, 0]),
    ((255, 255, 255), [255, 121, 255]),
    ((128, 0, 255), [255, 81, 0]),
    ((200, 200, 50), [91, 231, 255]),
    ((168, 159, 99), [127, 178, 223]),
];

fn one_pixel(y: u8, cb: u8, cr: u8) -> Planes {
    let plane = |v: u8| Plane {
        width: 1,
        height: 1,
        stride: 1,
        data: vec![v],
    };
    Planes {
        width: 1,
        height: 1,
        planes: vec![plane(y), plane(cb), plane(cr)],
    }
}

fn within_one_step(got: &[u8], want: &[u8; 3]) -> bool {
    got.iter().zip(want).all(|(g, w)| g.abs_diff(*w) <= 1)
}

#[test]
fn full_range_colour_conversion_is_within_one_step_of_ffmpeg() {
    for ((y, cb, cr), want) in FFMPEG_YUV_TO_RGB {
        let rgb = planes_to_rgb(&one_pixel(y, cb, cr)).unwrap();
        assert!(
            within_one_step(&rgb, &want),
            "YCbCr ({y}, {cb}, {cr}): got {rgb:?}, ffmpeg {want:?}"
        );
    }
}

#[test]
fn black_and_white_luma_without_chroma_convert_to_the_same_grey() {
    for y in [0u8, 1, 16, 128, 235, 254, 255] {
        assert_eq!(planes_to_rgb(&one_pixel(y, 128, 128)).unwrap(), [y; 3]);
    }
}

#[test]
fn flat_jpeg_decodes_to_ffmpegs_constant_planes() {
    let planes = mjpeg::decode_planes(FLAT_16X16).unwrap();
    assert_eq!((planes.width, planes.height), (16, 16));
    let sizes: Vec<(usize, usize)> = planes.planes.iter().map(|p| (p.width, p.height)).collect();
    assert_eq!(sizes, vec![(16, 16), (8, 8), (8, 8)]);
    for (plane, value) in planes.planes.iter().zip([168u8, 159, 99]) {
        for y in 0..plane.height {
            assert!(
                plane.row(y).iter().all(|v| *v == value),
                "plane row {y} is not flat at {value}"
            );
        }
    }
}

#[test]
fn flat_jpeg_rgb_is_within_one_step_of_ffmpegs_conversion() {
    let planes = mjpeg::decode_planes(FLAT_16X16).unwrap();
    let rgb = planes_to_rgb(&planes).unwrap();
    let (pixels, rest) = rgb.as_chunks::<3>();
    assert!(rest.is_empty());
    assert_eq!(pixels.len(), 16 * 16);
    for pixel in pixels {
        assert!(within_one_step(pixel, &[127, 178, 223]), "{pixel:?}");
    }
}
