use fileid_meta::exif::{self, Tag, Value};
use std::fmt::Write;

#[global_allocator]
static ALLOC: bench_util::CountingAlloc = bench_util::CountingAlloc;

#[path = "../../../meta_cases.rs"]
mod cases;

fn ascii(exif: &exif::Exif<'_>, tag: Tag) -> Option<String> {
    match exif.get(tag)? {
        Value::Ascii(parts) => parts.first().map(|p| String::from_utf8_lossy(p).into_owned()),
        _ => None,
    }
}

fn coordinate(exif: &exif::Exif<'_>, value: Tag, reference: Tag) -> Option<(String, Vec<f64>)> {
    let dms = match exif.get(value)? {
        Value::Rational(r) => r.iter().map(|r| r.to_f64()).collect(),
        _ => return None,
    };
    Some((exif.get(reference)?.to_string(), dms))
}

pub fn engine_read(bytes: &[u8]) -> Option<cases::Fields> {
    let exif = exif::read(bytes).ok()?;
    Some(cases::Fields {
        model: exif
            .get(Tag::MODEL)
            .map(|v| v.to_string().trim_matches('"').to_string()),
        latitude: coordinate(&exif, Tag::GPS_LATITUDE, Tag::GPS_LATITUDE_REF),
        longitude: coordinate(&exif, Tag::GPS_LONGITUDE, Tag::GPS_LONGITUDE_REF),
        date_original: ascii(&exif, Tag::DATE_TIME_ORIGINAL),
        offset_original: ascii(&exif, Tag::OFFSET_TIME_ORIGINAL),
        subsec_original: ascii(&exif, Tag::SUB_SEC_TIME_ORIGINAL),
        date_digitized: ascii(&exif, Tag::DATE_TIME_DIGITIZED),
        orientation: exif.get(Tag::ORIENTATION).and_then(|v| v.get_uint(0)),
        color_space: exif.get(Tag::COLOR_SPACE).and_then(|v| v.get_uint(0)),
    })
}

pub fn dump(bytes: &[u8], out: &mut String) -> bool {
    let Ok(exif) = exif::read(bytes) else {
        return false;
    };
    for field in exif.fields() {
        writeln!(
            out,
            "{}/{:?}/{:04x}={}",
            field.ifd, field.tag.context, field.tag.number, field.value
        )
        .unwrap();
    }
    true
}

fn main() {
    cases::main("in-house");
}
