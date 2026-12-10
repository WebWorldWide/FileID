//! Zero-dependency JSON for FileID.
//!
//! - [`Value`]: a JSON tree whose objects keep keys sorted ([`Map`] is a `BTreeMap`), so it writes the same bytes
//!   serde_json without `preserve_order` writes.
//! - [`Parser`]: a strict RFC 8259 pull parser (nesting capped at 127, no panics on any input) that typed decoders
//!   drive directly, without building a tree.
//! - [`ToJson`] / [`FromJson`]: implemented for the std types and, through [`object!`], [`string_enum!`] and
//!   [`tagged_union!`], for structs and enums with serde's field rules (rename, default, skip-if, unknown fields
//!   ignored or denied).
//! - [`json!`]: builds a [`Value`] from JSON-like syntax.
//! - [`minified!`]: an embedded JSON document with its whitespace removed at compile time.
//!
//! Output is byte-identical to serde_json 1.x (escapes, integer and float text, field order); errors read like
//! serde_json's (`missing field `x` at line 1 column 2`).

#![forbid(unsafe_code)]

mod error;
mod float;
mod impls;
mod macros;
#[doc(hidden)]
pub mod minify;
mod pow10;
mod read;
mod value;
mod write;

pub use error::{Error, Result};
pub use impls::JsonKey;
pub use read::{Num, Parser};
pub use value::{Map, Number, Value, ValueIndex};

/// Writes `self` as compact JSON.
pub trait ToJson {
    fn write_json(&self, out: &mut Vec<u8>);

    /// The value as a tree. The default writes and re-parses; leaf types build the tree directly.
    fn to_json_value(&self) -> Value {
        let mut out = Vec::new();
        self.write_json(&mut out);
        match std::str::from_utf8(&out).ok().map(|text| Parser::new(text).value()) {
            Some(Ok(value)) => value,
            _ => Value::Null,
        }
    }
}

/// Reads `Self` from the next JSON value of a [`Parser`].
pub trait FromJson: Sized {
    fn from_json(p: &mut Parser<'_>) -> Result<Self>;

    /// The value of a struct field that is absent from the input: an error, except for `Option` (`None`).
    #[doc(hidden)]
    fn absent(name: &'static str) -> Result<Self> {
        Err(Error::missing_field(name))
    }
}

/// Parses exactly one JSON value (whitespace around it allowed) into `T`.
pub fn from_str<T: FromJson>(text: &str) -> Result<T> {
    let mut parser = Parser::new(text);
    let value = T::from_json(&mut parser).map_err(|error| parser.place(error))?;
    parser.finish()?;
    Ok(value)
}

/// [`from_str`] over bytes, which must be UTF-8.
pub fn from_slice<T: FromJson>(bytes: &[u8]) -> Result<T> {
    match std::str::from_utf8(bytes) {
        Ok(text) => from_str(text),
        Err(error) => {
            let text = std::str::from_utf8(&bytes[..error.valid_up_to()]).unwrap_or_default();
            let at = Parser::new(text);
            Err(at.locate_end(Error::custom("invalid unicode code point")))
        }
    }
}

/// Converts a tree into `T` with the same rules as parsing it; errors carry no position.
pub fn from_value<T: FromJson>(value: Value) -> Result<T> {
    let mut text = Vec::new();
    value.write(&mut text);
    let text = String::from_utf8(text).map_err(Error::custom)?;
    from_str(&text).map_err(Error::without_position)
}

/// The value as a tree. Always `Ok`; the `Result` keeps serde_json's signature.
#[allow(clippy::unnecessary_wraps)]
pub fn to_value<T: ToJson>(value: T) -> Result<Value> {
    Ok(value.to_json_value())
}

/// Compact JSON text. Always `Ok`; the `Result` keeps serde_json's signature.
#[allow(clippy::unnecessary_wraps)]
pub fn to_string<T: ToJson + ?Sized>(value: &T) -> Result<String> {
    let mut out = Vec::with_capacity(128);
    value.write_json(&mut out);
    String::from_utf8(out).map_err(Error::custom)
}

/// Compact JSON bytes. Always `Ok`; the `Result` keeps serde_json's signature.
#[allow(clippy::unnecessary_wraps)]
pub fn to_vec<T: ToJson + ?Sized>(value: &T) -> Result<Vec<u8>> {
    let mut out = Vec::with_capacity(128);
    value.write_json(&mut out);
    Ok(out)
}

/// Writes compact JSON to `writer` in one `write_all`.
pub fn to_writer<W: std::io::Write, T: ToJson + ?Sized>(mut writer: W, value: &T) -> Result<()> {
    thread_local! {
        static SCRATCH: std::cell::RefCell<Vec<u8>> = const { std::cell::RefCell::new(Vec::new()) };
    }
    SCRATCH.with(|scratch| match scratch.try_borrow_mut() {
        Ok(mut buffer) => {
            buffer.clear();
            value.write_json(&mut buffer);
            let written = writer.write_all(&buffer);
            // A rare huge document should not pin its buffer for the thread's lifetime.
            if buffer.capacity() > 1 << 20 {
                *buffer = Vec::new();
            }
            written.map_err(Error::io)
        }
        Err(_) => writer.write_all(&to_vec(value)?).map_err(Error::io),
    })
}

/// JSON laid out as serde_json's pretty printer does (two-space indent).
#[allow(clippy::unnecessary_wraps)]
pub fn to_vec_pretty<T: ToJson + ?Sized>(value: &T) -> Result<Vec<u8>> {
    let compact = to_vec(value)?;
    let mut out = Vec::new();
    write::prettify(&compact, &mut out);
    Ok(out)
}

pub fn to_string_pretty<T: ToJson + ?Sized>(value: &T) -> Result<String> {
    String::from_utf8(to_vec_pretty(value)?).map_err(Error::custom)
}

pub fn to_writer_pretty<W: std::io::Write, T: ToJson + ?Sized>(mut writer: W, value: &T) -> Result<()> {
    writer.write_all(&to_vec_pretty(value)?).map_err(Error::io)
}

/// Writers for hand-written [`ToJson`] impls, with serde_json's escaping and number layout.
pub mod ser {
    pub use crate::write::{write_f32, write_f64, write_i64, write_str, write_u64};

    /// Appends `,"key":` (or `{"key":` for the first member); finish with [`end_object`].
    #[inline]
    pub fn key(out: &mut Vec<u8>, start: usize, quoted_key_colon: &str) {
        out.push(if out.len() == start { b'{' } else { b',' });
        out.extend_from_slice(quoted_key_colon.as_bytes());
    }

    /// Closes an object whose members were written with [`key`] after `start = out.len()`.
    #[inline]
    pub fn end_object(out: &mut Vec<u8>, start: usize) {
        if out.len() == start {
            out.push(b'{');
        }
        out.push(b'}');
    }
}
