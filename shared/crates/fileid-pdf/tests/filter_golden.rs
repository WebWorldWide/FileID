//! Filter output checked against reference vectors: Python's `base64`, `binascii` and `zlib`, and hand-worked PNG rows.

use fileid_pdf::PdfError;
use fileid_pdf::filters::ascii::{ascii_hex, ascii85, run_length};
use fileid_pdf::filters::inflate::inflate;
use fileid_pdf::filters::predictor::{self, Params};
use fileid_pdf::filters::{Decoded, FilterSpec, decode_chain};

const CAP: usize = 1 << 20;

fn unhex(text: &str) -> Vec<u8> {
    (0..text.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&text[i..i + 2], 16).unwrap())
        .collect()
}

fn spec(name: &str) -> FilterSpec {
    FilterSpec {
        name: name.as_bytes().to_vec(),
        params: None,
    }
}

/// `base64.a85encode` output for the given input (hex), so each row is reference data.
const ASCII85_REFERENCE: &[(&str, &str)] = &[
    ("00000000", "z"),
    ("ffffffffff", "s8W-!rr"),
    ("00112233445566778899aabbccddeeff", "!\"gD26rdiCLmb9Tbh_^e"),
    ("4d616e20697320", "9jqo^BlbB"),
    ("6162", "@:B"),
    ("616263", "@:E^"),
    ("61626364", "@:E_W"),
    ("010203040506070809", "!<N?+\"U52;#l"),
];

#[test]
fn ascii85_matches_the_python_reference_for_every_tail_length() {
    for (plain, encoded) in ASCII85_REFERENCE {
        assert_eq!(
            ascii85(encoded.as_bytes()).unwrap(),
            unhex(plain),
            "{encoded}"
        );
    }
}

#[test]
fn ascii85_zero_group_shortcut_works_twice_in_a_row() {
    assert_eq!(ascii85(b"9jqo^zz~>").unwrap(), b"Man \0\0\0\0\0\0\0\0");
}

#[test]
fn ascii85_adobe_delimiters_and_spaces_are_ignored() {
    assert_eq!(ascii85(b"<~ 9jqo ^BlbB ~>").unwrap(), b"Man is ");
}

#[test]
fn ascii_hex_matches_the_python_reference() {
    assert_eq!(
        ascii_hex(b"48656c6c6f2c2046696c65494421>"),
        unhex("48656c6c6f2c2046696c65494421")
    );
}

#[test]
fn ascii_hex_ignores_a_stray_opening_angle_bracket() {
    assert_eq!(ascii_hex(b"<4142>"), b"AB");
}

#[test]
fn run_length_end_of_data_inside_the_stream_stops_decoding() {
    assert_eq!(run_length(&[0, b'a', 128, 0, b'b'], CAP).unwrap(), b"a");
}

#[test]
fn run_length_literal_run_longer_than_the_input_keeps_what_is_there() {
    assert_eq!(run_length(&[5, b'a', b'b'], CAP).unwrap(), b"ab");
}

#[test]
fn run_length_repeat_code_without_its_byte_is_dropped() {
    assert_eq!(run_length(&[255], CAP).unwrap(), b"");
}

const ZLIB_PAYLOAD: &[u8] =
    b"FileID PDF lab golden text. FileID PDF lab golden text. FileID PDF lab golden text. ";

/// `zlib.compress(ZLIB_PAYLOAD, level)` for levels 0, 1 and 9.
const ZLIB_REFERENCE: &[&str] = &[
    "7801015400abff46696c65494420504446206c616220676f6c64656e20746578742e2046696c65494420504446206c616220676f6c64656e20746578742e2046696c65494420504446206c616220676f6c64656e20746578742e20876b1b67",
    "780173cbcc49f5745108707153c8494c5248cfcf4949cd532849ad28d1537023530e00876b1b67",
    "78da73cbcc49f5745108707153c8494c5248cfcf4949cd532849ad28d1537023530e00876b1b67",
];

#[test]
fn inflate_matches_python_zlib_at_every_level() {
    for reference in ZLIB_REFERENCE {
        let got = inflate(&unhex(reference), CAP).unwrap();
        assert!(got.complete, "{reference}");
        assert_eq!(got.data, ZLIB_PAYLOAD);
    }
}

#[test]
fn inflate_matches_python_raw_deflate_without_a_zlib_header() {
    let got = inflate(&unhex("2b4a2c5748494dcb492c495548cfcf4949cd0300"), CAP).unwrap();
    assert_eq!(
        (got.complete, got.data.as_slice()),
        (true, &b"raw deflate golden"[..])
    );
}

#[test]
fn inflate_refuses_a_zlib_preset_dictionary() {
    assert_eq!(
        inflate(&[0x78, 0x20, 0, 0, 0, 0], CAP).err(),
        Some(PdfError::Unsupported("zlib preset dictionary"))
    );
}

#[test]
fn inflate_stops_quietly_at_the_reserved_block_type() {
    let got = inflate(&[0x07], CAP).unwrap();
    assert_eq!((got.complete, got.data.len()), (false, 0));
}

#[test]
fn inflate_refuses_a_stored_block_whose_length_is_past_the_cap() {
    let packed = [0x01, 0x03, 0x00, 0xFC, 0xFF, b'a', b'b', b'c'];
    assert_eq!(
        inflate(&packed, 2).err(),
        Some(PdfError::LimitExceeded("inflate output"))
    );
}

#[test]
fn png_up_filter_adds_the_row_above() {
    let rows = [2, 1, 2, 3, 2, 1, 1, 1];
    let p = Params {
        predictor: 12,
        columns: 3,
        ..Params::default()
    };
    assert_eq!(
        predictor::apply(rows.to_vec(), p).unwrap(),
        [1, 2, 3, 2, 3, 4]
    );
}

#[test]
fn png_none_filter_only_strips_the_tag_bytes() {
    let rows = [0, 7, 8, 0, 9, 10];
    let p = Params {
        predictor: 12,
        columns: 2,
        ..Params::default()
    };
    assert_eq!(predictor::apply(rows.to_vec(), p).unwrap(), [7, 8, 9, 10]);
}

#[test]
fn decode_chain_applies_ascii_hex_then_flate_in_listed_order() {
    let hex = format!("{}>", ZLIB_REFERENCE[2]);
    let chain = [spec("ASCIIHexDecode"), spec("FlateDecode")];
    assert_eq!(
        decode_chain(hex.as_bytes(), &chain, CAP).unwrap(),
        Decoded::Data(ZLIB_PAYLOAD.to_vec())
    );
}

#[test]
fn decode_chain_names_an_unknown_filter_as_unsupported() {
    assert_eq!(
        decode_chain(b"x", &[spec("Mystery")], CAP).err(),
        Some(PdfError::Unsupported("unknown stream filter"))
    );
}
