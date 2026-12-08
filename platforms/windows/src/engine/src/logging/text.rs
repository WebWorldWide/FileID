//! The human-readable line `tracing_subscriber::fmt` wrote with ANSI colours off, byte for byte:
//! `2024-06-12T15:30:12.123456Z  WARN target: message key=value`. The message and error text have terminal control
//! characters escaped; other values are written with `Debug`, and `log.*` fields are left out.

use std::fmt::{self, Write as _};
use std::time::Duration;

use fileid_log::Level;

use super::json_lines::write_timestamp;
use super::subscriber::Fields;

pub(crate) fn write_line(out: &mut String, since_epoch: Duration, level: Level, target: Option<&str>, record: &dyn Fn(&mut dyn Fields)) -> fmt::Result {
    write_timestamp(out, since_epoch)?;
    out.write_str(match level {
        Level::TRACE => " TRACE ",
        Level::DEBUG => " DEBUG ",
        Level::INFO => "  INFO ",
        Level::WARN => "  WARN ",
        Level::ERROR => " ERROR ",
    })?;
    if let Some(target) = target {
        out.write_str(target)?;
        out.write_str(": ")?;
    }
    let mut fields = TextFields { out, first: true, result: Ok(()) };
    record(&mut fields);
    fields.result?;
    out.write_char('\n')
}

struct TextFields<'a> {
    out: &'a mut String,
    first: bool,
    result: fmt::Result,
}

impl Fields for TextFields<'_> {
    fn debug(&mut self, name: &str, value: &dyn fmt::Debug) {
        if self.result.is_err() || name.starts_with("log.") {
            return;
        }
        if !self.first {
            self.result = self.out.write_char(' ');
        }
        self.first = false;
        self.result = match name {
            "message" => write!(Escaped(self.out), "{value:?}"),
            name => write!(self.out, "{}={value:?}", name.strip_prefix("r#").unwrap_or(name)),
        };
    }

    fn str(&mut self, name: &str, value: &str) {
        if name == "message" { self.debug(name, &format_args!("{value}")) } else { self.debug(name, &value) }
    }

    fn error(&mut self, name: &str, value: &(dyn std::error::Error + 'static)) {
        match value.source() {
            Some(source) => self.debug(name, &format_args!("{} {name}.sources={}", EscapedDisplay(value), Sources(source))),
            None => self.debug(name, &format_args!("{}", EscapedDisplay(value))),
        }
    }
}

/// Writes terminal control characters (ESC, BEL, BS, FF, DEL and the C1 range) as visible escapes.
struct Escaped<'a, W: fmt::Write + ?Sized>(&'a mut W);

impl<W: fmt::Write + ?Sized> fmt::Write for Escaped<'_, W> {
    fn write_str(&mut self, text: &str) -> fmt::Result {
        let mut clean_from = 0;
        for (at, ch) in text.char_indices() {
            let replacement = match ch {
                '\x1b' => "\\x1b",
                '\x07' => "\\x07",
                '\x08' => "\\x08",
                '\x0c' => "\\x0c",
                '\x7f' => "\\x7f",
                '\u{80}'..='\u{9f}' => {
                    self.0.write_str(&text[clean_from..at])?;
                    clean_from = at + ch.len_utf8();
                    write!(self.0, "\\u{{{:x}}}", ch as u32)?;
                    continue;
                }
                _ => continue,
            };
            self.0.write_str(&text[clean_from..at])?;
            clean_from = at + 1;
            self.0.write_str(replacement)?;
        }
        self.0.write_str(&text[clean_from..])
    }
}

struct EscapedDisplay<'a>(&'a (dyn std::error::Error + 'static));

impl fmt::Display for EscapedDisplay<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(Escaped(f), "{}", self.0)
    }
}

impl fmt::Debug for EscapedDisplay<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(self, f)
    }
}

/// An error's source chain as `[first, second]`.
struct Sources<'a>(&'a (dyn std::error::Error + 'static));

impl fmt::Display for Sources<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut list = f.debug_list();
        let mut next = Some(self.0);
        while let Some(error) = next {
            list.entry(&EscapedDisplay(error));
            next = error.source();
        }
        list.finish()
    }
}
