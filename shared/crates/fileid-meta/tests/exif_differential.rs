//! Proves the in-house EXIF reader returns exactly what kamadak-exif returns: the same success or failure, the same
//! fields in the same order with the same values, and the same rendering of every value.

mod common;

use std::io::Cursor;

use common::{Rng, corpus, mutants_per_run, mutate, random_tiff, wrap_heif, wrap_jpeg, wrap_png, wrap_webp};
use fileid_meta::exif as meta;
use meta::{Context, Field, Rational, SRational, Tag, Value};

fn theirs_context(context: exif::Context) -> Context {
    match context {
        exif::Context::Tiff => Context::Tiff,
        exif::Context::Exif => Context::Exif,
        exif::Context::Gps => Context::Gps,
        exif::Context::Interop => Context::Interop,
        _ => unreachable!("kamadak-exif defines four contexts"),
    }
}

fn theirs_value(value: &exif::Value) -> Value {
    match value {
        exif::Value::Byte(v) => Value::Byte(v.clone()),
        exif::Value::Ascii(v) => Value::Ascii(v.clone()),
        exif::Value::Short(v) => Value::Short(v.clone()),
        exif::Value::Long(v) => Value::Long(v.clone()),
        exif::Value::Rational(v) => Value::Rational(
            v.iter()
                .map(|r| Rational {
                    num: r.num,
                    denom: r.denom,
                })
                .collect(),
        ),
        exif::Value::SByte(v) => Value::SByte(v.clone()),
        exif::Value::Undefined(v, _) => Value::Undefined(v.clone()),
        exif::Value::SShort(v) => Value::SShort(v.clone()),
        exif::Value::SLong(v) => Value::SLong(v.clone()),
        exif::Value::SRational(v) => Value::SRational(
            v.iter()
                .map(|r| SRational {
                    num: r.num,
                    denom: r.denom,
                })
                .collect(),
        ),
        exif::Value::Float(v) => Value::Float(v.clone()),
        exif::Value::Double(v) => Value::Double(v.clone()),
        exif::Value::Unknown(type_code, count, offset) => Value::Unknown {
            type_code: *type_code,
            count: *count,
            offset: *offset,
        },
    }
}

fn theirs_fields(exif: &exif::Exif) -> Vec<Field> {
    exif.fields()
        .map(|f| Field {
            ifd: f.ifd_num.index(),
            tag: Tag::new(theirs_context(f.tag.context()), f.tag.number()),
            value: theirs_value(&f.value),
        })
        .collect()
}

fn same_fields(a: &[Field], b: &[Field]) -> bool {
    a.len() == b.len()
        && a.iter()
            .zip(b)
            .all(|(x, y)| x.ifd == y.ifd && x.tag == y.tag && format!("{:?}", x.value) == format!("{:?}", y.value))
}

#[derive(Default)]
struct Tally {
    both_ok: usize,
    both_err: usize,
    fields: usize,
}

fn compare_fields(label: &str, data: &[u8], theirs: &exif::Exif, mine: &meta::Exif<'_>) -> usize {
    let a = theirs_fields(theirs);
    let b: Vec<Field> = mine.fields().collect();
    assert!(
        same_fields(&a, &b),
        "{label}: field lists differ\ntheirs: {a:?}\nmine:   {b:?}\ndata: {data:02x?}"
    );
    assert_eq!(theirs.little_endian(), mine.is_little_endian(), "{label}: byte order");
    for (their, field) in theirs.fields().zip(&b) {
        let want = their.value.display_as(exif::Tag::Model).to_string();
        assert_eq!(want, field.value.to_string(), "{label}: rendering of {:?}", field.tag);
        let looked_up = theirs.get_field(their.tag, their.ifd_num).expect("their own field");
        let mine_one = mine.get_in(their.ifd_num.index(), field.tag).expect("my own field");
        assert_eq!(
            format!("{:?}", theirs_value(&looked_up.value)),
            format!("{mine_one:?}"),
            "{label}: lookup of {:?} in IFD {}",
            field.tag,
            field.ifd
        );
    }
    a.len()
}

fn check_container(label: &str, data: &[u8], tally: &mut Tally) {
    let theirs = exif::Reader::new().read_from_container(&mut Cursor::new(data));
    let mine = meta::read(data);
    match (&theirs, &mine) {
        (Ok(t), Ok(m)) => {
            tally.both_ok += 1;
            tally.fields += compare_fields(label, data, t, m);
        }
        (Err(_), Err(_)) => tally.both_err += 1,
        (Ok(t), Err(e)) => panic!(
            "{label}: kamadak read {} fields, mine failed with {e}\ndata: {data:02x?}",
            t.fields().count()
        ),
        (Err(e), Ok(_)) => panic!("{label}: kamadak failed with {e}, mine succeeded\ndata: {data:02x?}"),
    }
}

fn check_lenient(label: &str, data: &[u8], tally: &mut Tally) {
    let theirs = exif::Reader::new()
        .continue_on_error(true)
        .read_raw(data.to_vec())
        .or_else(|error| error.distill_partial_result(|_| {}));
    let mine = meta::read_tiff_lenient(data);
    match (&theirs, &mine) {
        (Ok(t), Ok(m)) => {
            tally.both_ok += 1;
            tally.fields += compare_fields(label, data, t, m);
        }
        (Err(_), Err(_)) => tally.both_err += 1,
        (Ok(_), Err(e)) => panic!("{label}: kamadak lenient read succeeded, mine failed with {e}\ndata: {data:02x?}"),
        (Err(e), Ok(_)) => panic!("{label}: kamadak lenient read failed with {e}, mine succeeded\ndata: {data:02x?}"),
    }
}

fn check_all(label: &str, data: &[u8], tally: &mut Tally) {
    check_container(label, data, tally);
    check_lenient(label, data, tally);
}

fn image_files() -> Vec<std::path::PathBuf> {
    corpus(&[
        "jpg", "jpeg", "png", "webp", "heic", "heif", "avif", "tif", "tiff", "dng", "arw", "cr2", "nef", "orf",
    ])
}

#[test]
fn real_files_read_identically() {
    let mut tally = Tally::default();
    let files = image_files();
    for path in &files {
        let Ok(data) = std::fs::read(path) else { continue };
        let label = path.display().to_string();
        check_all(&label, &data, &mut tally);
        let head = &data[..data.len().min(256 * 1024)];
        check_all(&format!("{label} (256 KiB head)"), head, &mut tally);
    }
    eprintln!(
        "real files: {} read, {} readable by both, {} unreadable by both, {} fields compared",
        files.len(),
        tally.both_ok,
        tally.both_err,
        tally.fields
    );
    assert!(
        tally.both_ok >= 8,
        "the repository and vendored sample images must hold EXIF"
    );
}

#[test]
fn mutated_real_files_read_identically() {
    let mut rng = Rng(0x9e37_79b9_7f4a_7c15);
    let files = image_files();
    let bases: Vec<Vec<u8>> = files
        .iter()
        .filter_map(|p| std::fs::read(p).ok())
        .map(|d| d[..d.len().min(64 * 1024)].to_vec())
        .collect();
    assert!(!bases.is_empty());
    let mut tally = Tally::default();
    let runs = mutants_per_run() / 2;
    for i in 0..runs {
        let base = &bases[rng.below(bases.len())];
        let mutant = mutate(&mut rng, base);
        check_all(&format!("real-file mutant {i}"), &mutant, &mut tally);
    }
    eprintln!(
        "mutated real files: {runs} mutants, {} both read, {} both rejected, {} fields",
        tally.both_ok, tally.both_err, tally.fields
    );
}

#[test]
fn generated_exif_reads_identically_in_every_container() {
    let mut rng = Rng(0x0123_4567_89ab_cdef);
    let mut tally = Tally::default();
    let runs = mutants_per_run() / 8;
    let mut readable = [0usize; 5];
    for i in 0..runs {
        let tiff = random_tiff(&mut rng);
        let wrapped = [
            tiff.clone(),
            wrap_jpeg(&mut rng, &tiff),
            wrap_png(&mut rng, &tiff),
            wrap_webp(&mut rng, &tiff),
            wrap_heif(&mut rng, &tiff),
        ];
        for (kind, data) in wrapped.iter().enumerate() {
            check_all(&format!("generated {i} container {kind}"), data, &mut tally);
            readable[kind] += usize::from(meta::read(data).is_ok());
        }
    }
    eprintln!(
        "generated: {runs} structures x5 containers, {} both read, {} both rejected, {} fields",
        tally.both_ok, tally.both_err, tally.fields
    );
    eprintln!("readable per container (tiff, jpeg, png, webp, heif): {readable:?}");
    assert!(
        readable.iter().all(|&n| n > runs / 2),
        "every container kind must be exercised, or the test proves nothing"
    );
    assert!(
        tally.both_ok > runs,
        "most generated files must be readable, or the test proves nothing"
    );
}

#[test]
fn mutated_generated_exif_reads_identically() {
    let mut rng = Rng(0xfeed_face_cafe_beef);
    let mut tally = Tally::default();
    let runs = mutants_per_run();
    for i in 0..runs {
        let tiff = random_tiff(&mut rng);
        let base = match rng.below(5) {
            0 => tiff,
            1 => wrap_jpeg(&mut rng, &tiff),
            2 => wrap_png(&mut rng, &tiff),
            3 => wrap_webp(&mut rng, &tiff),
            _ => wrap_heif(&mut rng, &tiff),
        };
        let mutant = mutate(&mut rng, &base);
        check_all(&format!("generated mutant {i}"), &mutant, &mut tally);
    }
    eprintln!(
        "mutated generated: {runs} mutants, {} both read, {} both rejected, {} fields",
        tally.both_ok, tally.both_err, tally.fields
    );
    assert!(tally.both_ok > runs / 10, "too few mutants stayed readable");
}
