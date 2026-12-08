//! The cell grid a frame is drawn into.

use std::ops::{Index, IndexMut};

use super::layout::Rect;
use super::style::{Color, Modifier, Style};
use super::text::Span;
use super::unicode::{cluster_width, graphemes};

const INLINE: usize = 14;

/// A grapheme cluster, stored inline when short (every symbol the UI draws is). Length 0 is
/// a cell nothing was drawn into: it shows as a space, but appending to it replaces the space.
#[derive(Clone, Debug)]
enum Symbol {
    Inline { len: u8, bytes: [u8; INLINE] },
    Heap(Box<str>),
}

impl Symbol {
    const NONE: Symbol = Symbol::Inline {
        len: 0,
        bytes: [0; INLINE],
    };

    fn new(s: &str) -> Symbol {
        if s.len() <= INLINE {
            let mut bytes = [0u8; INLINE];
            bytes[..s.len()].copy_from_slice(s.as_bytes());
            Symbol::Inline {
                len: s.len() as u8,
                bytes,
            }
        } else {
            Symbol::Heap(s.into())
        }
    }

    fn as_str(&self) -> &str {
        match self {
            Symbol::Inline { len: 0, .. } => " ",
            Symbol::Inline { len, bytes } => {
                std::str::from_utf8(&bytes[..usize::from(*len)]).unwrap_or(" ")
            }
            Symbol::Heap(s) => s,
        }
    }

    fn is_none(&self) -> bool {
        matches!(self, Symbol::Inline { len: 0, .. })
    }
}

#[derive(Clone, Debug)]
pub struct Cell {
    symbol: Symbol,
    pub fg: Color,
    pub bg: Color,
    pub modifier: Modifier,
}

impl PartialEq for Cell {
    fn eq(&self, other: &Cell) -> bool {
        self.symbol() == other.symbol()
            && self.fg == other.fg
            && self.bg == other.bg
            && self.modifier == other.modifier
    }
}

impl Cell {
    pub const EMPTY: Cell = Cell {
        symbol: Symbol::NONE,
        fg: Color::Reset,
        bg: Color::Reset,
        modifier: Modifier::empty(),
    };

    pub fn symbol(&self) -> &str {
        self.symbol.as_str()
    }

    pub fn set_symbol(&mut self, symbol: &str) -> &mut Cell {
        self.symbol = Symbol::new(symbol);
        self
    }

    pub fn append_symbol(&mut self, extra: &str) -> &mut Cell {
        if self.symbol.is_none() {
            self.symbol = Symbol::new(extra);
        } else {
            let mut s = String::with_capacity(self.symbol().len() + extra.len());
            s.push_str(self.symbol());
            s.push_str(extra);
            self.symbol = Symbol::new(&s);
        }
        self
    }

    pub fn set_style(&mut self, style: Style) -> &mut Cell {
        if let Some(c) = style.fg {
            self.fg = c;
        }
        if let Some(c) = style.bg {
            self.bg = c;
        }
        self.modifier = self.modifier.union(style.add_modifier);
        self
    }

    pub fn reset(&mut self) {
        *self = Cell::EMPTY;
    }

    /// Columns the symbol covers on screen.
    pub fn width(&self) -> u16 {
        match &self.symbol {
            Symbol::Inline { len: 0 | 1, .. } => 1,
            _ => cluster_width(self.symbol()),
        }
    }
}

pub struct Buffer {
    area: Rect,
    content: Vec<Cell>,
}

impl Buffer {
    pub fn empty(area: Rect) -> Buffer {
        Buffer {
            area,
            content: vec![Cell::EMPTY; area.area() as usize],
        }
    }

    pub fn area(&self) -> Rect {
        self.area
    }

    pub fn content(&self) -> &[Cell] {
        &self.content
    }

    #[cfg(test)]
    pub fn content_mut(&mut self) -> &mut [Cell] {
        &mut self.content
    }

    fn index_of(&self, x: u16, y: u16) -> usize {
        assert!(
            x >= self.area.x && x < self.area.right() && y >= self.area.y && y < self.area.bottom(),
            "cell ({x}, {y}) outside {:?}",
            self.area
        );
        usize::from(y - self.area.y) * usize::from(self.area.width) + usize::from(x - self.area.x)
    }

    pub fn resize(&mut self, area: Rect) {
        self.content.clear();
        self.content.resize(area.area() as usize, Cell::EMPTY);
        self.area = area;
    }

    pub fn reset(&mut self) {
        self.content.fill(Cell::EMPTY);
    }

    pub fn set_style(&mut self, area: Rect, style: Style) {
        let area = self.area.intersection(area);
        for y in area.top()..area.bottom() {
            let start = self.index_of(area.x, y);
            for cell in &mut self.content[start..start + usize::from(area.width)] {
                cell.set_style(style);
            }
        }
    }

    /// Writes `text` from (x, y) within `max_width` columns and the buffer's right edge, one
    /// grapheme per cell, clearing the cells a wide grapheme covers. Returns where it stopped.
    pub fn set_stringn(
        &mut self,
        mut x: u16,
        y: u16,
        text: &str,
        max_width: usize,
        style: Style,
    ) -> (u16, u16) {
        let max_width = u16::try_from(max_width).unwrap_or(u16::MAX);
        let mut remaining = self.area.right().saturating_sub(x).min(max_width);
        for g in graphemes(text) {
            if g.contains(char::is_control) {
                continue;
            }
            let width = cluster_width(g);
            if width == 0 {
                continue;
            }
            let Some(left) = remaining.checked_sub(width) else {
                break;
            };
            remaining = left;
            self[(x, y)].set_symbol(g).set_style(style);
            let next = x + width;
            x += 1;
            while x < next {
                self[(x, y)].reset();
                x += 1;
            }
        }
        (x, y)
    }

    pub fn set_span(&mut self, x: u16, y: u16, span: &Span<'_>, max_width: u16) -> (u16, u16) {
        self.set_stringn(x, y, &span.content, usize::from(max_width), span.style)
    }
}

impl Index<(u16, u16)> for Buffer {
    type Output = Cell;

    fn index(&self, (x, y): (u16, u16)) -> &Cell {
        &self.content[self.index_of(x, y)]
    }
}

impl IndexMut<(u16, u16)> for Buffer {
    fn index_mut(&mut self, (x, y): (u16, u16)) -> &mut Cell {
        let i = self.index_of(x, y);
        &mut self.content[i]
    }
}
