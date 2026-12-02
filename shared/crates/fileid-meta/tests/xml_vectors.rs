//! Known token streams for office-document XML and the points where malformed input ends the stream.

use fileid_meta::xml::{Event, Reader, resolve_reference};

fn events(source: &str) -> Vec<Result<Event<'_>, &'static str>> {
    let mut reader = Reader::new(source);
    let mut out = Vec::new();
    loop {
        match reader.next_event() {
            Ok(Event::Eof) => {
                out.push(Ok(Event::Eof));
                return out;
            }
            Ok(event) => out.push(Ok(event)),
            Err(error) => {
                out.push(Err(error.0));
                return out;
            }
        }
    }
}

#[test]
fn a_word_document_fragment() {
    let source = "\u{feff}<?xml version=\"1.0\"?><w:document xmlns:w=\"urn:w\"><w:p><w:r><w:t xml:space=\"preserve\">Fish &amp; chips&#33;</w:t></w:r><w:br/></w:p></w:document>";
    assert_eq!(
        events(source),
        vec![
            Ok(Event::Other),
            Ok(Event::Start("w:document")),
            Ok(Event::Start("w:p")),
            Ok(Event::Start("w:r")),
            Ok(Event::Start("w:t")),
            Ok(Event::Text("Fish ")),
            Ok(Event::Reference("amp")),
            Ok(Event::Text(" chips")),
            Ok(Event::Reference("#33")),
            Ok(Event::End("w:t")),
            Ok(Event::End("w:r")),
            Ok(Event::Empty("w:br")),
            Ok(Event::End("w:p")),
            Ok(Event::End("w:document")),
            Ok(Event::Eof),
        ]
    );
}

#[test]
fn quoted_attribute_values_may_contain_angle_brackets() {
    assert_eq!(
        events("<a b=\"x>y\" c='p\"q>'>t</a >"),
        vec![
            Ok(Event::Start("a")),
            Ok(Event::Text("t")),
            Ok(Event::End("a")),
            Ok(Event::Eof)
        ]
    );
}

#[test]
fn comments_cdata_and_processing_instructions_are_skipped_not_read() {
    assert_eq!(
        events("<a><!-- <b>x</b> --><![CDATA[<c>]]><?pi a > b?>z</a>"),
        vec![
            Ok(Event::Start("a")),
            Ok(Event::Other),
            Ok(Event::Other),
            Ok(Event::Other),
            Ok(Event::Text("z")),
            Ok(Event::End("a")),
            Ok(Event::Eof)
        ]
    );
}

#[test]
fn a_doctype_with_declarations_is_skipped_and_its_entities_are_not_expanded() {
    let source = "<!DOCTYPE a [<!ENTITY boom \"&boom;&boom;\"><!-- ] > -->]><a>&boom;</a>";
    assert_eq!(
        events(source),
        vec![
            Ok(Event::Other),
            Ok(Event::Start("a")),
            Ok(Event::Reference("boom")),
            Ok(Event::End("a")),
            Ok(Event::Eof)
        ]
    );
    assert_eq!(resolve_reference("boom"), None);
}

#[test]
fn the_first_malformed_construct_ends_the_stream() {
    let cases: [(&str, &str); 8] = [
        ("<a>x</b>", "Mismatched end tag"),
        ("</a>", "Unmatched end tag"),
        ("<a>x & y</a>", "Unclosed reference"),
        ("<a>x &amp</a>", "Unclosed reference"),
        ("<a", "Unclosed tag"),
        ("<a b=\"x>", "Unclosed tag"),
        ("<!-- never closed", "Unclosed markup declaration"),
        ("<a><", "Unclosed tag"),
    ];
    for (source, reason) in cases {
        let all = events(source);
        assert_eq!(all.last(), Some(&Err(reason)), "{source:?}");
    }
    let all = events("<a>kept</b>lost");
    assert_eq!(all[..2], [Ok(Event::Start("a")), Ok(Event::Text("kept"))]);
    assert_eq!(all.len(), 3);
}

#[test]
fn an_unclosed_element_at_the_end_of_input_is_not_an_error() {
    assert_eq!(
        events("<a>x"),
        vec![Ok(Event::Start("a")), Ok(Event::Text("x")), Ok(Event::Eof)]
    );
}

#[test]
fn references_resolve_to_characters_or_nothing() {
    for (name, want) in [
        ("amp", Some('&')),
        ("lt", Some('<')),
        ("gt", Some('>')),
        ("quot", Some('"')),
        ("apos", Some('\'')),
        ("#65", Some('A')),
        ("#x41", Some('A')),
        ("#x1F600", Some('😀')),
        ("#X41", None),
        ("#0", None),
        ("#xD800", None),
        ("#x110000", None),
        ("#+65", None),
        ("#-1", None),
        ("#", None),
        ("#x", None),
        ("#4294967296", None),
        ("nbsp", None),
        ("AMP", None),
        ("", None),
    ] {
        assert_eq!(resolve_reference(name), want, "{name:?}");
    }
}
