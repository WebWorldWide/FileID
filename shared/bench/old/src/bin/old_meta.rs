//! kamadak-exif 0.6.2, called as the engine called it before 77eb4dd6: `Reader::read_from_container` on the bytes, then
//! `get_field(tag, In::PRIMARY)` for each tag the engine reads.
use exif::{Context, In, Reader, Tag, Value};
use std::fmt::Write;

#[global_allocator]
static ALLOC: bench_util::CountingAlloc = bench_util::CountingAlloc;

#[path = "../../../meta_cases.rs"]
mod cases;

/// No tag has this number, so `display_as` falls back to kamadak's plain rendering, the one fileid-meta's `Display`
/// matches.
const PLAIN: Tag = Tag(Context::Tiff, 0xfffe);

fn ascii(exif: &exif::Exif, tag: Tag) -> Option<String> {
    match &exif.get_field(tag, In::PRIMARY)?.value {
        Value::Ascii(parts) => parts.first().map(|p| String::from_utf8_lossy(p).into_owned()),
        _ => None,
    }
}

fn coordinate(exif: &exif::Exif, value: Tag, reference: Tag) -> Option<(String, Vec<f64>)> {
    let dms = match &exif.get_field(value, In::PRIMARY)?.value {
        Value::Rational(r) => r.iter().map(|r| r.to_f64()).collect(),
        _ => return None,
    };
    Some((
        exif.get_field(reference, In::PRIMARY)?
            .value
            .display_as(PLAIN)
            .to_string(),
        dms,
    ))
}

fn uint(exif: &exif::Exif, tag: Tag) -> Option<u32> {
    exif.get_field(tag, In::PRIMARY).and_then(|f| f.value.get_uint(0))
}

fn read(bytes: &[u8]) -> Option<exif::Exif> {
    Reader::new().read_from_container(&mut std::io::Cursor::new(bytes)).ok()
}

pub fn engine_read(bytes: &[u8]) -> Option<cases::Fields> {
    let exif = read(bytes)?;
    Some(cases::Fields {
        model: exif
            .get_field(Tag::Model, In::PRIMARY)
            .map(|f| f.display_value().to_string().trim_matches('"').to_string()),
        latitude: coordinate(&exif, Tag::GPSLatitude, Tag::GPSLatitudeRef),
        longitude: coordinate(&exif, Tag::GPSLongitude, Tag::GPSLongitudeRef),
        date_original: ascii(&exif, Tag::DateTimeOriginal),
        offset_original: ascii(&exif, Tag::OffsetTimeOriginal),
        subsec_original: ascii(&exif, Tag::SubSecTimeOriginal),
        date_digitized: ascii(&exif, Tag::DateTimeDigitized),
        orientation: uint(&exif, Tag::Orientation),
        color_space: uint(&exif, Tag::ColorSpace),
    })
}

pub fn dump(bytes: &[u8], out: &mut String) -> bool {
    let Some(exif) = read(bytes) else {
        return false;
    };
    for field in exif.fields() {
        let value = field.value.display_as(PLAIN);
        writeln!(
            out,
            "{}/{:?}/{:04x}={value}",
            field.ifd_num.index(),
            field.tag.context(),
            field.tag.number()
        )
        .unwrap();
    }
    true
}

fn main() {
    cases::main("kamadak-exif");
}
