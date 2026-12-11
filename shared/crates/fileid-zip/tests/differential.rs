mod common;

use common::{Reference, Rng, payload, reference, zip_crate_archive};
use fileid_zip::{Archive, Limits};
use std::io::{Cursor, Read};
use std::path::{Path, PathBuf};

fn compare(bytes: &[u8], label: &str) -> bool {
    let expected = match reference(bytes) {
        Ok(expected) => expected,
        Err(_) => {
            if let Ok(mut ours) = Archive::new(
                Cursor::new(bytes),
                &Limits {
                    max_entries: 1_000_000,
                    ..Limits::default()
                },
            ) {
                let all_readable = (0..ours.len()).all(|i| ours.read_entry(i, u64::MAX).is_ok());
                assert!(
                    !all_readable || ours.is_empty(),
                    "{label}: zip crate refuses an archive that we read in full"
                );
            }
            return false;
        }
    };
    let limits = Limits {
        max_entries: 1_000_000,
        max_central_directory_bytes: 1 << 30,
        allow_zip64: true,
    };
    let mut ours = match Archive::new(Cursor::new(bytes), &limits) {
        Ok(ours) => ours,
        Err(error) => panic!("{label}: zip crate opens it but we refuse: {error}"),
    };
    assert_eq!(ours.len(), expected.len(), "{label}: entry count");
    for (index, want) in expected.iter().enumerate() {
        let info = ours.get(index).unwrap();
        assert_eq!(info.name(), want.name, "{label}: name of entry {index}");
        assert_eq!(info.size(), want.size, "{label}: size of {}", want.name);
        assert_eq!(info.is_dir(), want.is_dir, "{label}: is_dir of {}", want.name);
        assert_eq!(info.unix_mode(), want.unix_mode, "{label}: unix mode of {}", want.name);
        assert_eq!(
            info.enclosed_name(),
            want.enclosed,
            "{label}: enclosed name of {}",
            want.name
        );
        match &want.data {
            Ok(data) => {
                let whole = ours
                    .read_entry(index, u64::MAX)
                    .unwrap_or_else(|e| panic!("{label}: {} {e}", want.name));
                assert!(&whole == data, "{label}: bytes of {}", want.name);
                let mut streamed = Vec::new();
                ours.open(index).unwrap().read_to_end(&mut streamed).unwrap();
                assert!(&streamed == data, "{label}: streamed bytes of {}", want.name);
            }
            Err(_) => {
                assert!(
                    ours.read_entry(index, u64::MAX).is_err(),
                    "{label}: {} should fail",
                    want.name
                );
            }
        }
    }
    true
}

#[test]
fn generated_archives_read_identically_to_the_zip_crate() {
    let mut rng = Rng(0x9E37_79B9_7F4A_7C15);
    let sizes = [
        0usize, 1, 2, 3, 7, 8, 9, 255, 256, 257, 1000, 4096, 32767, 32768, 32769, 65535, 65536, 65537, 100_000,
        400_000, 1_500_000,
    ];
    let mut checked = 0;
    for &size in &sizes {
        for kind in 0..5 {
            let data = payload(kind, size, &mut rng);
            let archive = zip_crate_archive(&[(format!("f{kind}.bin"), data, true)]);
            assert!(compare(&archive, &format!("size {size} kind {kind}")));
            checked += 1;
        }
    }
    assert!(checked >= 100);
}

#[test]
fn mixed_archives_with_names_directories_and_stored_entries() {
    let mut rng = Rng(42);
    for round in 0..40 {
        let mut entries = Vec::new();
        entries.push(("docs/".to_string(), Vec::new(), false));
        for index in 0..(1 + rng.below(12)) {
            let name = match rng.below(5) {
                0 => format!("docs/ünï-{index}.xml"),
                1 => format!("word/media/img {index}.png"),
                2 => format!("a/b/c/d/{index}.txt"),
                3 => format!("日本語/{index}.txt"),
                _ => format!("f{index}"),
            };
            let len = rng.below(60_000);
            entries.push((name, payload(rng.below(5), len, &mut rng), rng.below(2) == 0));
        }
        assert!(compare(&zip_crate_archive(&entries), &format!("round {round}")));
    }
}

fn corpus_files() -> Vec<PathBuf> {
    let roots: Vec<PathBuf> = match std::env::var("FILEID_ZIP_CORPUS") {
        Ok(list) => list.split(':').map(PathBuf::from).collect(),
        Err(_) => [
            "/Applications",
            "/opt/homebrew/Cellar",
            "/usr/local/bin",
            "/Library/Application Support",
        ]
        .iter()
        .map(PathBuf::from)
        .collect(),
    };
    let mut found = Vec::new();
    for root in roots {
        walk(&root, 0, &mut found);
    }
    found.sort();
    found
}

fn corpus_limit() -> usize {
    std::env::var("FILEID_ZIP_CORPUS_MAX")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(400)
}

fn walk(path: &Path, depth: usize, found: &mut Vec<PathBuf>) {
    if found.len() >= corpus_limit() || depth > 7 {
        return;
    }
    let Ok(meta) = std::fs::symlink_metadata(path) else {
        return;
    };
    if meta.is_dir() {
        if let Ok(read) = std::fs::read_dir(path) {
            for entry in read.flatten() {
                walk(&entry.path(), depth + 1, found);
            }
        }
    } else if meta.is_file() && meta.len() < 40_000_000 {
        let ext = path
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        if [
            "zip", "docx", "xlsx", "pptx", "epub", "jar", "whl", "odt", "apk", "key", "pages", "numbers",
        ]
        .contains(&ext.as_str())
        {
            found.push(path.to_path_buf());
        }
    }
}

#[test]
fn real_archives_on_this_machine_read_identically_to_the_zip_crate() {
    let files = corpus_files();
    let mut compared = 0;
    let mut skipped = 0;
    for path in &files {
        let Ok(bytes) = std::fs::read(path) else { continue };
        if compare(&bytes, &path.display().to_string()) {
            compared += 1;
        } else {
            skipped += 1;
        }
    }
    eprintln!(
        "real archives: {} found, {compared} compared, {skipped} refused by the zip crate",
        files.len()
    );
    if !files.is_empty() {
        assert!(compared > 0, "found archives but none could be compared");
    }
}

#[allow(dead_code)]
fn _use(_: Reference) {}

#[test]
fn enclosed_names_match_the_zip_crate_for_hostile_names() {
    let alphabet: [&str; 9] = ["a", "b", ".", "..", "/", "\\", ":", "C:", "\u{e9}"];
    let mut rng = Rng(0xABCD);
    let mut seen = std::collections::HashSet::new();
    let mut entries = Vec::new();
    for _ in 0..4000 {
        let parts = 1 + rng.below(7);
        let name: String = (0..parts).map(|_| alphabet[rng.below(alphabet.len())]).collect();
        if seen.insert(name.clone()) {
            entries.push((name, Vec::new(), false));
        }
    }
    let archive = zip_crate_archive(&entries);
    let expected = reference(&archive).unwrap();
    let ours = Archive::new(
        Cursor::new(&archive),
        &Limits {
            max_entries: 100_000,
            ..Limits::default()
        },
    )
    .unwrap();
    assert_eq!(ours.len(), expected.len());
    let mut refused = 0;
    for (index, want) in expected.iter().enumerate() {
        let info = ours.get(index).unwrap();
        let network_prefix = want.name.starts_with(['/', '\\']) && want.name[1..].starts_with(['/', '\\']);
        let bytes = want.name.as_bytes();
        let after_drive = if bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' {
            &bytes[2..]
        } else {
            bytes
        };
        let windows_colon = cfg!(windows) && after_drive.contains(&b':');
        if network_prefix {
            assert!(
                info.enclosed_name().is_none(),
                "network prefix must be refused: {:?}",
                want.name
            );
            refused += 1;
        } else if windows_colon {
            assert!(
                info.enclosed_name().is_none(),
                "a colon past the drive is refused on Windows: {:?}",
                want.name
            );
        } else {
            assert_eq!(info.enclosed_name(), want.enclosed, "enclosed name of {:?}", want.name);
        }
        assert_eq!(info.is_dir(), want.is_dir, "is_dir of {:?}", want.name);
    }
    assert!(refused > 0);
}
