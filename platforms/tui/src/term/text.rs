//! Styled text: spans of one style, lines of spans, and multi-line text.

use std::borrow::Cow;

use super::style::Style;
use super::unicode::str_width;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Span<'a> {
    pub content: Cow<'a, str>,
    pub style: Style,
}

impl<'a> Span<'a> {
    pub fn raw(content: impl Into<Cow<'a, str>>) -> Span<'a> {
        Span {
            content: content.into(),
            style: Style::default(),
        }
    }

    pub fn styled(content: impl Into<Cow<'a, str>>, style: Style) -> Span<'a> {
        Span {
            content: content.into(),
            style,
        }
    }

    pub fn width(&self) -> usize {
        str_width(&self.content)
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Line<'a> {
    pub spans: Vec<Span<'a>>,
}

impl Line<'_> {
    pub fn width(&self) -> usize {
        self.spans.iter().map(Span::width).sum()
    }
}

impl<'a> From<Vec<Span<'a>>> for Line<'a> {
    fn from(spans: Vec<Span<'a>>) -> Self {
        Line { spans }
    }
}

impl<'a> From<Span<'a>> for Line<'a> {
    fn from(span: Span<'a>) -> Self {
        Line { spans: vec![span] }
    }
}

impl<'a> From<&'a str> for Line<'a> {
    fn from(s: &'a str) -> Self {
        Line::from(Span::raw(s))
    }
}

impl From<String> for Line<'_> {
    fn from(s: String) -> Self {
        Line::from(Span::raw(s))
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Text<'a> {
    pub lines: Vec<Line<'a>>,
}

impl<'a> From<Vec<Line<'a>>> for Text<'a> {
    fn from(lines: Vec<Line<'a>>) -> Self {
        Text { lines }
    }
}

impl<'a> From<Line<'a>> for Text<'a> {
    fn from(line: Line<'a>) -> Self {
        Text { lines: vec![line] }
    }
}

impl<'a> From<Span<'a>> for Text<'a> {
    fn from(span: Span<'a>) -> Self {
        Text::from(Line::from(span))
    }
}
