//! Proves the in-house XML tokenizer produces exactly the event stream quick-xml produces (with the settings the
//! engine uses): same events, same payloads, same point of failure, same resolution of references.

mod common;

use common::{Rng, corpus, mutants_per_run, mutate, random_xml, repo_root};
use fileid_meta::xml::{self, Event, Reader};
use quick_xml::events::Event as Theirs;
use quick_xml::reader::Reader as TheirReader;

#[derive(Debug, PartialEq)]
enum Seen {
    Start(String),
    Empty(String),
    End(String),
    Text(String),
    Reference(String),
    Other,
    Eof,
    Failed,
}

fn theirs(source: &str) -> Vec<Seen> {
    let mut reader = TheirReader::from_str(source);
    reader.config_mut().trim_text(false);
    let mut out = Vec::new();
    loop {
        let seen = match reader.read_event() {
            Ok(Theirs::Start(e)) => Seen::Start(String::from_utf8_lossy(e.name().as_ref()).into_owned()),
            Ok(Theirs::Empty(e)) => Seen::Empty(String::from_utf8_lossy(e.name().as_ref()).into_owned()),
            Ok(Theirs::End(e)) => Seen::End(String::from_utf8_lossy(e.name().as_ref()).into_owned()),
            Ok(Theirs::Text(t)) => Seen::Text(t.decode().expect("a str decodes").into_owned()),
            Ok(Theirs::GeneralRef(r)) => Seen::Reference(r.decode().expect("a str decodes").into_owned()),
            Ok(Theirs::Eof) => Seen::Eof,
            Ok(_) => Seen::Other,
            Err(_) => Seen::Failed,
        };
        let last = matches!(seen, Seen::Eof | Seen::Failed);
        out.push(seen);
        if last {
            return out;
        }
    }
}

fn mine(source: &str) -> Vec<Seen> {
    let mut reader = Reader::new(source);
    let mut out = Vec::new();
    loop {
        let seen = match reader.next_event() {
            Ok(Event::Start(n)) => Seen::Start(n.to_string()),
            Ok(Event::Empty(n)) => Seen::Empty(n.to_string()),
            Ok(Event::End(n)) => Seen::End(n.to_string()),
            Ok(Event::Text(t)) => Seen::Text(t.to_string()),
            Ok(Event::Reference(r)) => Seen::Reference(r.to_string()),
            Ok(Event::Other) => Seen::Other,
            Ok(Event::Eof) => Seen::Eof,
            Err(_) => Seen::Failed,
        };
        let last = matches!(seen, Seen::Eof | Seen::Failed);
        out.push(seen);
        if last {
            return out;
        }
    }
}

fn theirs_resolution(name: &str) -> Option<String> {
    let reference = quick_xml::events::BytesRef::new(name);
    if let Ok(Some(ch)) = reference.resolve_char_ref() {
        return Some(ch.to_string());
    }
    quick_xml::escape::resolve_predefined_entity(name).map(str::to_string)
}

#[derive(Default)]
struct Tally {
    documents: usize,
    ended_cleanly: usize,
    failed: usize,
    events: usize,
    references: usize,
}

fn check(label: &str, source: &str, tally: &mut Tally) {
    let a = theirs(source);
    let b = mine(source);
    if a != b {
        let at = a
            .iter()
            .zip(&b)
            .position(|(x, y)| x != y)
            .unwrap_or(a.len().min(b.len()));
        panic!(
            "{label}: event {at} differs\ntheirs: {:?}\nmine:   {:?}\nsource: {source:?}",
            a.get(at.saturating_sub(2)..(at + 2).min(a.len())),
            b.get(at.saturating_sub(2)..(at + 2).min(b.len())),
        );
    }
    tally.documents += 1;
    tally.events += a.len();
    if a.last() == Some(&Seen::Eof) {
        tally.ended_cleanly += 1;
    } else {
        tally.failed += 1;
    }
    for seen in &a {
        if let Seen::Reference(name) = seen {
            tally.references += 1;
            assert_eq!(
                theirs_resolution(name),
                xml::resolve_reference(name).map(|c| c.to_string()),
                "{label}: reference {name:?}"
            );
        }
    }
}

fn xml_files() -> Vec<std::path::PathBuf> {
    let mut files = corpus(&[
        "xml", "svg", "plist", "html", "xhtml", "rels", "xsd", "dtd", "xaml", "csproj", "resx", "xsl", "ui", "kml",
    ]);
    files.push(repo_root().join("platforms/linux/data/io.github.fileid.FileID.metainfo.xml"));
    if let Some(list) = std::env::var_os("FILEID_META_XML_LIST")
        && let Ok(text) = std::fs::read_to_string(list)
    {
        files.extend(text.lines().filter(|l| !l.is_empty()).map(std::path::PathBuf::from));
    }
    files
}

#[test]
fn real_documents_tokenize_identically() {
    let mut tally = Tally::default();
    let files = xml_files();
    for path in &files {
        let Ok(bytes) = std::fs::read(path) else { continue };
        let source = String::from_utf8_lossy(&bytes);
        check(&path.display().to_string(), &source, &mut tally);
    }
    eprintln!(
        "real documents: {} read, {} ended cleanly, {} stopped at a malformed construct, {} events, {} references",
        tally.documents, tally.ended_cleanly, tally.failed, tally.events, tally.references
    );
    assert!(
        tally.ended_cleanly >= 20,
        "the repository and vendored documents must include well-formed XML"
    );
}

#[test]
fn generated_documents_tokenize_identically() {
    let mut rng = Rng(0x1357_9bdf_2468_ace0);
    let mut tally = Tally::default();
    for i in 0..mutants_per_run() {
        check(&format!("generated {i}"), &random_xml(&mut rng), &mut tally);
    }
    eprintln!(
        "generated: {} documents, {} ended cleanly, {} stopped early, {} events, {} references",
        tally.documents, tally.ended_cleanly, tally.failed, tally.events, tally.references
    );
    assert!(
        tally.ended_cleanly > tally.documents / 20,
        "too few generated documents were well formed"
    );
    assert!(
        tally.failed > tally.documents / 20,
        "too few generated documents were malformed"
    );
}

#[test]
fn mutated_documents_tokenize_identically() {
    let mut rng = Rng(0x0ddb_a11_cafe_f00d);
    let mut tally = Tally::default();
    let mut bases: Vec<String> = (0..400).map(|_| random_xml(&mut rng)).collect();
    for path in xml_files().iter().take(600) {
        if let Ok(bytes) = std::fs::read(path) {
            bases.push(String::from_utf8_lossy(&bytes[..bytes.len().min(8 * 1024)]).into_owned());
        }
    }
    for i in 0..mutants_per_run() {
        let base = &bases[rng.below(bases.len())];
        let mutant = mutate(&mut rng, base.as_bytes());
        check(&format!("mutant {i}"), &String::from_utf8_lossy(&mutant), &mut tally);
    }
    eprintln!(
        "mutated: {} documents, {} ended cleanly, {} stopped early, {} events",
        tally.documents, tally.ended_cleanly, tally.failed, tally.events
    );
}
