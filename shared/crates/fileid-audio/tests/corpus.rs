//! Every corpus file is read and compared with the tags symphonia 0.5.5 gave for it when the corpus was built
//! (see `gen_corpus.py` for how the files are made and `expected.tsv` for what they must give).

use std::collections::BTreeMap;
use std::path::PathBuf;

use fileid_audio::{Field, Tag};

fn dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests")
}

fn unescape(s: &str) -> String {
    let mut out = String::new();
    let mut chars = s.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match chars.next() {
            Some('n') => out.push('\n'),
            Some('r') => out.push('\r'),
            Some('t') => out.push('\t'),
            Some('x') => {
                let hex: String = chars.by_ref().take(2).collect();
                out.push(char::from(u8::from_str_radix(&hex, 16).unwrap()));
            }
            Some(other) => out.push(other),
            None => {}
        }
    }
    out
}

fn expected() -> BTreeMap<String, Vec<Tag>> {
    let text = std::fs::read_to_string(dir().join("expected.tsv")).unwrap();
    let mut map = BTreeMap::new();
    let mut lines = text.lines();
    while let Some(head) = lines.next() {
        let (name, count) = head.split_once('\t').unwrap();
        let mut tags = Vec::new();
        for _ in 0..count.parse::<usize>().unwrap() {
            let line = lines.next().unwrap();
            let mut parts = line.splitn(3, '\t');
            let field = match parts.next().unwrap() {
                "title" => Field::Title,
                "artist" => Field::Artist,
                "album_artist" => Field::AlbumArtist,
                _ => Field::Album,
            };
            let numeric = parts.next().unwrap() == "int";
            tags.push(Tag {
                field,
                value: unescape(parts.next().unwrap()),
                numeric,
            });
        }
        map.insert(name.to_owned(), tags);
    }
    map
}

#[test]
fn every_corpus_file_gives_the_tags_symphonia_gave() {
    let expected = expected();
    let mut checked = 0;
    for entry in std::fs::read_dir(dir().join("corpus")).unwrap() {
        let path = entry.unwrap().path();
        let name = path.file_name().unwrap().to_string_lossy().into_owned();
        let want = expected
            .get(&name)
            .unwrap_or_else(|| panic!("{name} has no expected entry"));
        let bytes = std::fs::read(&path).unwrap();
        assert_eq!(&fileid_audio::read_tags_from_slice(&bytes), want, "{name} from memory");
        assert_eq!(
            &fileid_audio::read_tags(std::fs::File::open(&path).unwrap()),
            want,
            "{name} from a file"
        );
        checked += 1;
    }
    assert_eq!(checked, expected.len(), "corpus and expected.tsv list different files");
    assert!(checked > 200);
}

#[test]
fn the_corpus_covers_every_container_and_encoding_the_engine_reads() {
    let expected = expected();
    let with_tags = |ext: &str| expected.iter().any(|(n, t)| n.ends_with(ext) && !t.is_empty());
    for ext in [
        "mp3", "mp2", "flac", "m4a", "mp4", "mov", "ogg", "opus", "oga", "wav", "aiff", "caf", "mka", "webm", "mkv",
        "aac",
    ] {
        let has_file = expected.keys().any(|n| n.ends_with(ext));
        assert!(has_file, "no {ext} file in the corpus");
    }
    for ext in ["mp3", "flac", "m4a", "ogg", "opus", "wav", "aac"] {
        assert!(with_tags(ext), "no {ext} file with tags in the corpus");
    }
    let all: Vec<&Tag> = expected.values().flatten().collect();
    assert!(all.iter().any(|t| t.value.contains('\u{65e5}')), "no CJK value");
    assert!(
        all.iter().any(|t| t.value.contains('\u{1f3b5}')),
        "no astral-plane value"
    );
    assert!(
        expected.keys().any(|n| n.contains("enc_1")),
        "no UTF-16 with a byte-order mark"
    );
    assert!(expected.keys().any(|n| n.contains("multi")), "no multi-valued frames");
    assert!(expected.keys().any(|n| n.contains("unsync")), "no unsynchronisation");
}
