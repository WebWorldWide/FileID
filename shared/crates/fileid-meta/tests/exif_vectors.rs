//! Hand-built EXIF files with known contents, and the failure rules the reader shares with its former reference.

mod common;

use common::{Rng, wrap_heif, wrap_jpeg, wrap_png, wrap_webp};
use fileid_meta::exif::{self, Context, Rational, Tag, Value};

fn entry(out: &mut Vec<u8>, tag: u16, kind: u16, count: u32, value: [u8; 4]) {
    out.extend_from_slice(&tag.to_le_bytes());
    out.extend_from_slice(&kind.to_le_bytes());
    out.extend_from_slice(&count.to_le_bytes());
    out.extend_from_slice(&value);
}

fn rationals(parts: &[(u32, u32)]) -> Vec<u8> {
    parts
        .iter()
        .flat_map(|&(n, d)| n.to_le_bytes().into_iter().chain(d.to_le_bytes()))
        .collect()
}

/// A little-endian TIFF: IFD0 (Model, Orientation, Exif and GPS pointers), an Exif IFD with the capture time and its
/// offset, and a GPS IFD at 38 degrees 30 minutes north, 90 degrees 15 minutes west.
fn camera_tiff() -> Vec<u8> {
    let mut out = b"II*\0\x08\0\0\0".to_vec();
    out.extend_from_slice(&4u16.to_le_bytes());
    entry(&mut out, 0x0110, 2, 13, 62u32.to_le_bytes());
    entry(&mut out, 0x0112, 3, 1, [6, 0, 0, 0]);
    entry(&mut out, 0x8769, 4, 1, 76u32.to_le_bytes());
    entry(&mut out, 0x8825, 4, 1, 134u32.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    assert_eq!(out.len(), 62);
    out.extend_from_slice(b"Canon EOS R5\0\0");
    assert_eq!(out.len(), 76);
    out.extend_from_slice(&2u16.to_le_bytes());
    entry(&mut out, 0x9003, 2, 20, 106u32.to_le_bytes());
    entry(&mut out, 0x9011, 2, 7, 126u32.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    assert_eq!(out.len(), 106);
    out.extend_from_slice(b"2026:09:19 18:30:00\0");
    out.extend_from_slice(b"-05:00\0");
    out.push(0);
    assert_eq!(out.len(), 134);
    out.extend_from_slice(&4u16.to_le_bytes());
    entry(&mut out, 0x0001, 2, 2, *b"N\0\0\0");
    entry(&mut out, 0x0002, 5, 3, 188u32.to_le_bytes());
    entry(&mut out, 0x0003, 2, 2, *b"W\0\0\0");
    entry(&mut out, 0x0004, 5, 3, 212u32.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&rationals(&[(38, 1), (30, 1), (0, 1)]));
    out.extend_from_slice(&rationals(&[(90, 1), (15, 1), (0, 1)]));
    out
}

fn assert_camera(exif: &exif::Exif<'_>) {
    assert_eq!(exif.get(Tag::MODEL), Some(Value::Ascii(vec![b"Canon EOS R5".to_vec()])));
    assert_eq!(exif.get(Tag::MODEL).unwrap().to_string(), "\"Canon EOS R5\"");
    assert_eq!(exif.get(Tag::ORIENTATION).unwrap().get_uint(0), Some(6));
    assert_eq!(
        exif.get(Tag::DATE_TIME_ORIGINAL),
        Some(Value::Ascii(vec![b"2026:09:19 18:30:00".to_vec()]))
    );
    assert_eq!(
        exif.get(Tag::OFFSET_TIME_ORIGINAL),
        Some(Value::Ascii(vec![b"-05:00".to_vec()]))
    );
    assert_eq!(exif.get(Tag::GPS_LATITUDE_REF), Some(Value::Ascii(vec![b"N".to_vec()])));
    let Some(Value::Rational(latitude)) = exif.get(Tag::GPS_LATITUDE) else {
        panic!("latitude")
    };
    assert_eq!(
        latitude,
        vec![
            Rational { num: 38, denom: 1 },
            Rational { num: 30, denom: 1 },
            Rational { num: 0, denom: 1 }
        ]
    );
    assert_eq!(
        exif.get(Tag::GPS_LONGITUDE_REF),
        Some(Value::Ascii(vec![b"W".to_vec()]))
    );
    assert_eq!(exif.get(Tag::COLOR_SPACE), None);
    assert_eq!(exif.get_in(1, Tag::MODEL), None);
    assert_eq!(exif.fields().count(), 8);
    assert!(exif.is_little_endian());
}

#[test]
fn reads_a_bare_tiff() {
    let tiff = camera_tiff();
    assert_camera(&exif::read(&tiff).unwrap());
    assert_camera(&exif::read_tiff_lenient(&tiff).unwrap());
}

#[test]
fn reads_the_same_fields_from_every_container() {
    let tiff = camera_tiff();
    let mut rng = Rng(7);
    for (name, wrapped) in [
        ("jpeg", wrap_jpeg(&mut rng, &tiff)),
        ("png", wrap_png(&mut rng, &tiff)),
        ("webp", wrap_webp(&mut rng, &tiff)),
        ("heif", wrap_heif(&mut rng, &tiff)),
    ] {
        let exif = exif::read(&wrapped).unwrap_or_else(|e| panic!("{name}: {e}"));
        assert_camera(&exif);
    }
}

#[test]
fn the_last_of_a_duplicated_tag_wins() {
    let mut tiff = b"II*\0\x08\0\0\0".to_vec();
    tiff.extend_from_slice(&2u16.to_le_bytes());
    entry(&mut tiff, 0x0112, 3, 1, [3, 0, 0, 0]);
    entry(&mut tiff, 0x0112, 3, 1, [8, 0, 0, 0]);
    tiff.extend_from_slice(&0u32.to_le_bytes());
    let exif = exif::read(&tiff).unwrap();
    assert_eq!(exif.fields().count(), 2);
    assert_eq!(exif.get(Tag::ORIENTATION).unwrap().get_uint(0), Some(8));
}

#[test]
fn fields_of_a_later_ifd_are_not_primary() {
    let mut tiff = b"MM\0*\0\0\0\x08".to_vec();
    tiff.extend_from_slice(&0u16.to_be_bytes());
    tiff.extend_from_slice(&14u32.to_be_bytes());
    tiff.extend_from_slice(&1u16.to_be_bytes());
    tiff.extend_from_slice(&[0x01, 0x12, 0, 3, 0, 0, 0, 1, 0, 6, 0, 0]);
    tiff.extend_from_slice(&0u32.to_be_bytes());
    let exif = exif::read(&tiff).unwrap();
    assert_eq!(exif.get(Tag::ORIENTATION), None);
    assert_eq!(exif.get_in(1, Tag::ORIENTATION).unwrap().get_uint(0), Some(6));
    assert!(!exif.is_little_endian());
}

#[test]
fn a_truncated_second_ifd_fails_strictly_but_keeps_the_first_when_lenient() {
    let mut tiff = camera_tiff();
    let next_ifd_at = 8 + 2 + 4 * 12;
    let past_the_end = tiff.len() as u32 - 1;
    tiff[next_ifd_at..next_ifd_at + 4].copy_from_slice(&past_the_end.to_le_bytes());
    assert!(exif::read(&tiff).is_err());
    let lenient = exif::read_tiff_lenient(&tiff).unwrap();
    assert_camera_prefix(&lenient);
}

fn assert_camera_prefix(exif: &exif::Exif<'_>) {
    assert_eq!(exif.get(Tag::ORIENTATION).unwrap().get_uint(0), Some(6));
    assert!(exif.get(Tag::DATE_TIME_ORIGINAL).is_some());
}

#[test]
fn a_bad_pointer_fails_strictly_and_is_skipped_when_lenient() {
    let mut tiff = camera_tiff();
    tiff[8 + 2 + 2 * 12 + 8..8 + 2 + 2 * 12 + 12].copy_from_slice(&0xffff_0000u32.to_le_bytes());
    assert!(exif::read(&tiff).is_err());
    let lenient = exif::read_tiff_lenient(&tiff).unwrap();
    assert_eq!(lenient.get(Tag::DATE_TIME_ORIGINAL), None);
    assert!(lenient.get(Tag::GPS_LATITUDE).is_some());
}

#[test]
fn a_header_that_is_not_tiff_is_always_an_error() {
    assert!(exif::read_tiff_lenient(b"MM\0\x2b\0\0\0\x08").is_err());
    assert!(exif::read_tiff_lenient(b"XX*\0\x08\0\0\0").is_err());
    assert!(exif::read_tiff_lenient(b"II*\0").is_err());
    assert!(exif::read(b"").is_err());
    assert!(exif::read(b"GIF89a").is_err());
}

#[test]
fn unknown_field_types_are_kept_and_render_their_location() {
    let mut tiff = b"II*\0\x08\0\0\0".to_vec();
    tiff.extend_from_slice(&1u16.to_le_bytes());
    entry(&mut tiff, 0x0110, 99, 3, [1, 2, 3, 4]);
    tiff.extend_from_slice(&0u32.to_le_bytes());
    let exif = exif::read(&tiff).unwrap();
    let model = exif.get(Tag::MODEL).unwrap();
    assert_eq!(
        model,
        Value::Unknown {
            type_code: 99,
            count: 3,
            offset: 18
        }
    );
    assert_eq!(model.to_string(), "unknown value (type=99, count=3, offset=0x12)");
}

#[test]
fn values_render_like_a_plain_comma_list() {
    assert_eq!(Value::Short(vec![1, 2, 3]).to_string(), "1, 2, 3");
    assert_eq!(
        Value::Ascii(vec![b"a\"b\\".to_vec(), b"\xe9".to_vec()]).to_string(),
        "\"a\\\"b\\\\\", \"\\xe9\""
    );
    assert_eq!(Value::Undefined(vec![0, 0xab]).to_string(), "0x00ab");
    assert_eq!(Value::Rational(vec![Rational { num: 3, denom: 5 }]).to_string(), "3/5");
    assert_eq!(
        Value::SRational(vec![exif::SRational { num: -3, denom: 5 }]).to_string(),
        "-3/5"
    );
    assert_eq!(Value::Float(vec![1.5, -0.25]).to_string(), "1.5, -0.25");
    assert_eq!(Value::Ascii(Vec::new()).to_string(), "");
}

#[test]
fn container_detection_follows_the_first_bytes() {
    let tiff = camera_tiff();
    let mut rng = Rng(11);
    let jpeg = wrap_jpeg(&mut rng, &tiff);
    assert!(
        exif::read(&jpeg[..jpeg.len() - 10]).is_ok(),
        "a JPEG cut after the EXIF segment still reads"
    );
    assert!(
        exif::read(&jpeg[..20]).is_err(),
        "a JPEG cut inside the EXIF segment does not"
    );
    assert!(exif::read(b"\xff\xd8\xff\xd9").is_err());
    let context_check = Tag::new(Context::Exif, 0x9003);
    assert_eq!(context_check, Tag::DATE_TIME_ORIGINAL);
}
