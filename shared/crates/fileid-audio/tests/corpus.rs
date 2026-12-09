//! Every corpus file is read and compared with the tags symphonia 0.5.5 gave for it when the corpus was built
//! (see `gen_corpus.py` for how the files are made and `expected.tsv` for what they must give), except files in
//! `expected_added.tsv`: those carry AIFF, CAF, Matroska or ID3v1 tags symphonia did not read (`gen_tag_fixtures.py`
//! makes the hand-built ones), and give what that file lists instead.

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
    load("expected.tsv")
}

fn added() -> BTreeMap<String, Vec<Tag>> {
    load("expected_added.tsv")
}

fn load(file: &str) -> BTreeMap<String, Vec<Tag>> {
    let text = std::fs::read_to_string(dir().join(file)).unwrap();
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

/// Formats whose tags symphonia did not read; only these may differ from `expected.tsv`.
const NEW_TAG_FORMATS: [&str; 9] = ["aiff", "aifc", "caf", "mka", "mkv", "webm", "mp3", "aac", "mp2"];

fn is_subsequence(short: &[Tag], long: &[Tag]) -> bool {
    let mut rest = long.iter();
    short.iter().all(|t| rest.any(|l| l == t))
}

#[test]
fn every_corpus_file_gives_the_tags_symphonia_gave() {
    let expected = expected();
    let added = added();
    let mut checked = 0;
    for entry in std::fs::read_dir(dir().join("corpus")).unwrap() {
        let path = entry.unwrap().path();
        let name = path.file_name().unwrap().to_string_lossy().into_owned();
        let want = added
            .get(&name)
            .or_else(|| expected.get(&name))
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
    let listed = expected
        .keys()
        .chain(added.keys())
        .collect::<std::collections::BTreeSet<_>>();
    assert_eq!(
        checked,
        listed.len(),
        "the corpus and the expected files list different files"
    );
    assert!(checked > 250);
}

#[test]
fn added_tags_only_extend_what_symphonia_gave_for_the_new_formats() {
    let expected = expected();
    for (name, tags) in added() {
        let ext = name.rsplit('.').next().unwrap();
        assert!(
            NEW_TAG_FORMATS.contains(&ext),
            "{name}: only the new tag readers may change output"
        );
        if let Some(old) = expected.get(&name) {
            assert!(
                is_subsequence(old, &tags),
                "{name}: lost or reordered tags symphonia gave"
            );
            if matches!(ext, "mp3" | "aac" | "mp2") {
                let extra = &tags[old.len()..];
                assert!(tags.starts_with(old), "{name}: ID3v1 tags may only follow the others");
                assert!(
                    extra.iter().all(|t| old.iter().all(|o| o.field != t.field)),
                    "{name}: ID3v1 overrode a field"
                );
            }
        }
    }
}

#[test]
fn the_new_readers_cover_what_they_promise() {
    let added = added();
    let get = |name: &str| added.get(name).unwrap_or_else(|| panic!("{name} missing"));
    let fields = |name: &str| {
        get(name)
            .iter()
            .map(|t| (t.field, t.value.as_str()))
            .collect::<Vec<_>>()
    };
    assert_eq!(
        fields("mkv_targets.mka"),
        [
            (Field::Album, "Field Recordings, Vol. 2"),
            (Field::AlbumArtist, "Marlowe & The Hills"),
            (Field::Title, "Café Ünïcode 日本語 \u{1f3b5}"),
            (Field::Artist, "Björk Guðmundsdóttir"),
        ]
    );
    let no_targets = fields("mkv_no_targets.mka");
    assert!(
        no_targets.contains(&(Field::Album, "Album Without Targets")),
        "a missing Targets is level 50"
    );
    assert_eq!(
        no_targets.iter().filter(|(f, _)| *f == Field::AlbumArtist).count(),
        2,
        "repeated names all kept"
    );
    assert!(
        !no_targets.iter().any(|(_, v)| *v == "Nested Ignored"),
        "nested SimpleTags qualify their parent"
    );
    assert_eq!(fields("mkv_scoped_targets.mka"), [(Field::Title, "Track Title")]);
    assert_eq!(
        fields("id3v2_title_id3v1_rest.mp3"),
        [
            (Field::Title, "V2 Title"),
            (Field::Artist, "V1 Artist"),
            (Field::Album, "V1 Album")
        ],
        "ID3v1 fills only the fields ID3v2 left empty"
    );
    assert_eq!(fields("id3v1_1_latin1.mp3")[0], (Field::Title, "Café del Mar"));
    assert_eq!(
        fields("aiff_text_chunks.aiff")[1],
        (Field::Artist, "Björk Guðmundsdóttir")
    );
    assert_eq!(fields("caf_info_empty.caf"), [(Field::Artist, "Ada Marlowe")]);
    assert!(get("caf_info_huge_size.caf").is_empty() && get("aiff_huge_name.aiff").is_empty());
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
