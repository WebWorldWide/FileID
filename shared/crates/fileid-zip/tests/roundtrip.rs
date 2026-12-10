use fileid_zip::writer::{Builder, Method, deflate};
use fileid_zip::{Archive, Error, Limits};
use std::io::{Cursor, Read};

fn sample(len: usize) -> Vec<u8> {
    let mut state = 0x1234_5678u32;
    let words: [&[u8]; 6] = [b"<w:t>", b"</w:t>", b"hello ", b"world ", b"zip ", b"<w:p/>"];
    let mut out = Vec::new();
    while out.len() < len {
        state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        out.extend_from_slice(words[(state >> 24) as usize % words.len()]);
        if state & 0xF00 == 0 {
            out.push((state >> 8) as u8);
        }
    }
    out.truncate(len);
    out
}

#[test]
fn stored_and_deflate_entries_read_back_exactly() {
    let data = sample(300_000);
    let mut builder = Builder::new();
    builder.file("a.txt", b"alpha", Method::Stored);
    builder.file("dir/b.xml", &data, Method::Deflate);
    builder.file("empty", b"", Method::Deflate);
    let bytes = builder.finish();
    let mut archive = Archive::new(Cursor::new(&bytes), &Limits::default()).unwrap();
    assert_eq!(archive.len(), 3);
    assert_eq!(
        archive.read_entry(archive.index_of("a.txt").unwrap(), 10).unwrap(),
        b"alpha"
    );
    assert_eq!(archive.read_entry(1, u64::MAX).unwrap(), data);
    assert!(archive.read_entry(2, 0).unwrap().is_empty());
    let mut streamed = Vec::new();
    archive.open(1).unwrap().read_to_end(&mut streamed).unwrap();
    assert_eq!(streamed, data);
}

#[test]
fn stream_with_tiny_reads_matches_whole_read() {
    let data = sample(200_000);
    let mut builder = Builder::new();
    builder.file("x", &data, Method::Deflate);
    let bytes = builder.finish();
    let mut archive = Archive::new(Cursor::new(&bytes), &Limits::default()).unwrap();
    let mut reader = archive.open(0).unwrap();
    let mut out = Vec::new();
    let mut piece = [0u8; 7];
    loop {
        let count = reader.read(&mut piece).unwrap();
        if count == 0 {
            break;
        }
        out.extend_from_slice(&piece[..count]);
    }
    assert_eq!(out, data);
}

#[test]
fn zip64_records_are_read_when_allowed_and_refused_otherwise() {
    let mut builder = Builder::new().zip64();
    builder.file("big.bin", &sample(5000), Method::Deflate);
    builder.file("s", b"stored", Method::Stored);
    let bytes = builder.finish();
    let mut archive = Archive::new(Cursor::new(&bytes), &Limits::default()).unwrap();
    assert_eq!(archive.read_entry(0, u64::MAX).unwrap(), sample(5000));
    assert_eq!(archive.read_entry(1, u64::MAX).unwrap(), b"stored");
    let refused = Limits {
        allow_zip64: false,
        ..Limits::default()
    };
    assert!(matches!(
        Archive::new(Cursor::new(&bytes), &refused),
        Err(Error::Unsupported(_))
    ));
}

#[test]
fn more_than_65535_entries_need_zip64_and_respect_the_entry_limit() {
    let mut builder = Builder::new();
    for index in 0..70_000 {
        builder.file(&format!("f{index}"), b"", Method::Stored);
    }
    let bytes = builder.finish();
    let wide = Limits {
        max_entries: 100_000,
        ..Limits::default()
    };
    assert_eq!(Archive::new(Cursor::new(&bytes), &wide).unwrap().len(), 70_000);
    assert!(matches!(
        Archive::new(Cursor::new(&bytes), &Limits::default()),
        Err(Error::TooLarge(_))
    ));
}

#[test]
fn encrypted_entries_and_unknown_methods_are_refused_when_opened() {
    let mut builder = Builder::new();
    builder.encrypted("secret", b"x");
    builder.file("ok", b"fine", Method::Stored);
    let bytes = builder.finish();
    let mut archive = Archive::new(Cursor::new(&bytes), &Limits::default()).unwrap();
    assert!(archive.get(0).unwrap().is_encrypted());
    assert!(matches!(archive.read_entry(0, 100), Err(Error::Encrypted)));
    assert!(matches!(archive.open(0), Err(Error::Encrypted)));
    assert_eq!(archive.read_entry(1, 100).unwrap(), b"fine");
}

#[test]
fn an_entry_that_inflates_past_its_declared_size_is_refused() {
    let data = vec![b'a'; 100_000];
    let compressed = deflate(&data);
    let mut builder = Builder::new();
    builder.raw_deflate("lie", &compressed, 1000, 0);
    let bytes = builder.finish();
    let mut archive = Archive::new(Cursor::new(&bytes), &Limits::default()).unwrap();
    assert!(archive.read_entry(0, u64::MAX).is_err());
    let mut sink = Vec::new();
    assert!(archive.open(0).unwrap().read_to_end(&mut sink).is_err());
    assert!(sink.len() <= 1000);
}

#[test]
fn a_declared_size_beyond_what_deflate_can_make_is_refused_before_reading() {
    let mut builder = Builder::new().zip64();
    builder.raw_deflate("bomb", &deflate(b"abc"), 1 << 40, 0);
    let bytes = builder.finish();
    let mut archive = Archive::new(Cursor::new(&bytes), &Limits::default()).unwrap();
    assert!(matches!(archive.read_entry(0, u64::MAX), Err(Error::TooLarge(_))));
    assert!(matches!(archive.open(0), Err(Error::TooLarge(_))));
}

#[test]
fn the_caller_size_limit_applies_to_the_declared_size() {
    let mut builder = Builder::new();
    builder.file("n", &[7u8; 5000], Method::Deflate);
    let bytes = builder.finish();
    let mut archive = Archive::new(Cursor::new(&bytes), &Limits::default()).unwrap();
    assert!(matches!(archive.read_entry(0, 4999), Err(Error::TooLarge(_))));
    assert_eq!(archive.read_entry(0, 5000).unwrap().len(), 5000);
}

#[test]
fn a_wrong_checksum_is_an_error() {
    let mut builder = Builder::new();
    builder.raw_deflate("c", &deflate(b"hello hello hello"), 17, 0xDEAD_BEEF);
    let bytes = builder.finish();
    let mut archive = Archive::new(Cursor::new(&bytes), &Limits::default()).unwrap();
    assert!(archive.read_entry(0, 100).is_err());
    let mut sink = Vec::new();
    assert!(archive.open(0).unwrap().read_to_end(&mut sink).is_err());
}

#[test]
fn unsafe_names_have_no_enclosed_path() {
    let mut builder = Builder::new();
    for name in [
        "ok/a.txt",
        "../evil",
        "a/../../evil",
        "/abs",
        "C:/win",
        "a/./b",
        "a\\..\\..\\x",
        "d/",
        "a/../b",
    ] {
        builder.file(name, b"", Method::Stored);
    }
    let bytes = builder.finish();
    let archive = Archive::new(Cursor::new(&bytes), &Limits::default()).unwrap();
    let enclosed: Vec<Option<String>> = archive
        .entries()
        .map(|entry| entry.enclosed_name().map(|p| p.to_string_lossy().replace('\\', "/")))
        .collect();
    assert_eq!(
        enclosed,
        vec![
            Some("ok/a.txt".into()),
            None,
            None,
            Some("abs".into()),
            Some("win".into()),
            Some("a/b".into()),
            None,
            Some("d".into()),
            Some("b".into())
        ]
    );
}

#[test]
fn a_colon_past_the_start_never_leaves_the_root_on_windows() {
    let names = ["a/C:/evil", "a/C:evil", "a/x:stream", "a/file.txt:stream"];
    let mut builder = Builder::new();
    for name in names {
        builder.file(name, b"", Method::Stored);
    }
    let bytes = builder.finish();
    let archive = Archive::new(Cursor::new(&bytes), &Limits::default()).unwrap();
    let root = std::path::Path::new("extract-root");
    for entry in archive.entries() {
        let enclosed = entry.enclosed_name();
        if cfg!(windows) {
            assert_eq!(
                enclosed,
                None,
                "{}: Windows refuses a colon past the start",
                entry.name()
            );
        } else {
            let name = enclosed.expect("a colon is an ordinary character off Windows");
            assert!(
                root.join(&name).starts_with(root),
                "{} escaped to {name:?}",
                entry.name()
            );
        }
    }
}

#[test]
fn duplicate_names_are_refused() {
    let mut builder = Builder::new();
    builder.file("same", b"1", Method::Stored);
    builder.file("same", b"2", Method::Stored);
    assert!(Archive::new(Cursor::new(builder.finish()), &Limits::default()).is_err());
}
