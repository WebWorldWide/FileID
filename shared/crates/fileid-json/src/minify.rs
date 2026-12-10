//! Compile-time whitespace removal for JSON documents embedded with `include_str!` (see [`minified!`]).

/// Byte length of `text` without the whitespace between JSON tokens.
#[doc(hidden)]
pub const fn minified_len(text: &[u8]) -> usize {
    let (mut i, mut len, mut in_string, mut escaped) = (0, 0, false, false);
    while i < text.len() {
        let byte = text[i];
        if in_string {
            len += 1;
            if escaped {
                escaped = false;
            } else if byte == b'\\' {
                escaped = true;
            } else if byte == b'"' {
                in_string = false;
            }
        } else if !matches!(byte, b' ' | b'\t' | b'\n' | b'\r') {
            len += 1;
            in_string = byte == b'"';
        }
        i += 1;
    }
    len
}

/// `text` without the whitespace between JSON tokens; `N` must be [`minified_len`] of `text`.
#[doc(hidden)]
pub const fn minify<const N: usize>(text: &[u8]) -> [u8; N] {
    let mut out = [0u8; N];
    let (mut i, mut len, mut in_string, mut escaped) = (0, 0, false, false);
    while i < text.len() {
        let byte = text[i];
        let keep = if in_string {
            if escaped {
                escaped = false;
            } else if byte == b'\\' {
                escaped = true;
            } else if byte == b'"' {
                in_string = false;
            }
            true
        } else if matches!(byte, b' ' | b'\t' | b'\n' | b'\r') {
            false
        } else {
            in_string = byte == b'"';
            true
        };
        if keep {
            out[len] = byte;
            len += 1;
        }
        i += 1;
    }
    assert!(len == N, "minify: N is not minified_len(text)");
    out
}

/// A `&'static str` of the JSON text `$text` (usually `include_str!(..)`) with the whitespace between tokens removed
/// at compile time. Strings are copied byte for byte, so the document parses to the same value; only the binary gets
/// smaller and the parse has fewer bytes to skip.
///
/// ```
/// const DOC: &str = fileid_json::minified!("{\n  \"a b\": [1, 2],\n  \"c\": \"x\\\" y\"\n}\n");
/// assert_eq!(DOC, r#"{"a b":[1,2],"c":"x\" y"}"#);
/// ```
#[macro_export]
macro_rules! minified {
    ($text:expr) => {{
        const TEXT: &[u8] = $text.as_bytes();
        const LEN: usize = $crate::minify::minified_len(TEXT);
        const BYTES: [u8; LEN] = $crate::minify::minify::<LEN>(TEXT);
        match ::core::str::from_utf8(&BYTES) {
            Ok(text) => text,
            Err(_) => panic!("minified JSON is not UTF-8"),
        }
    }};
}
