//! Double-buffered drawing: each frame is drawn into a fresh buffer, compared with the
//! previous one, and only the changed cells are sent, in one write, with the fewest cursor
//! moves and style changes that reproduce them.

use std::io::{self, Write};

use super::buffer::{Buffer, Cell};
use super::layout::Rect;
use super::style::{Color, Modifier};
use super::widgets::Frame;

#[allow(dead_code)] // `Fixed` serves examples/frame_bench and tests.
enum Viewport {
    /// Follows the terminal's size, checked before every frame.
    Fullscreen,
    Fixed(Rect),
}

pub struct Terminal<W: Write> {
    out: W,
    viewport: Viewport,
    current: Buffer,
    previous: Buffer,
    bytes: Vec<u8>,
}

impl<W: Write> Terminal<W> {
    /// A terminal filling the whole window.
    pub fn new(out: W) -> io::Result<Terminal<W>> {
        let (width, height) = super::size()?;
        Ok(Terminal::with_area(
            out,
            Viewport::Fullscreen,
            Rect::new(0, 0, width, height),
        ))
    }

    /// A terminal of a fixed size that never queries the window.
    #[allow(dead_code)]
    pub fn fixed(out: W, area: Rect) -> Terminal<W> {
        Terminal::with_area(out, Viewport::Fixed(area), area)
    }

    fn with_area(out: W, viewport: Viewport, area: Rect) -> Terminal<W> {
        Terminal {
            out,
            viewport,
            current: Buffer::empty(area),
            previous: Buffer::empty(area),
            bytes: Vec::with_capacity(16 * 1024),
        }
    }

    /// The last frame drawn.
    #[allow(dead_code)]
    pub fn buffer(&self) -> &Buffer {
        &self.previous
    }

    pub fn draw(&mut self, render: impl FnOnce(&mut Frame<'_>)) -> io::Result<()> {
        self.bytes.clear();
        if matches!(self.viewport, Viewport::Fullscreen) {
            let (width, height) = super::size()?;
            let area = Rect::new(0, 0, width, height);
            if area != self.current.area() {
                self.current.resize(area);
                self.previous.resize(area);
                self.bytes.extend_from_slice(b"\x1b[2J");
            }
        }
        self.current.reset();
        render(&mut Frame {
            buffer: &mut self.current,
        });
        encode_diff(&self.previous, &self.current, &mut self.bytes);
        if !self.bytes.is_empty() {
            self.out.write_all(&self.bytes)?;
        }
        self.out.flush()?;
        std::mem::swap(&mut self.current, &mut self.previous);
        Ok(())
    }
}

const VISIBLE_ON_BLANK: Modifier = Modifier::REVERSED.union(Modifier::UNDERLINED);

/// Indices of the cells to send, in order. Covered columns of an unchanged or plain wide
/// cell are skipped; the columns under a wide emoji-presentation cluster are resent when
/// their content changed, and columns a styled wide cell used to cover are always resent,
/// because terminals do not reliably repaint either.
fn changed_cells(prev: &[Cell], next: &[Cell], mut emit: impl FnMut(usize)) {
    let len = prev.len().min(next.len());
    let mut i = 0;
    while i < len {
        let (current, previous) = (&next[i], &prev[i]);
        let width = usize::from(current.width());
        if current == previous {
            i += width.max(1);
            continue;
        }
        emit(i);
        let previous_width = usize::from(previous.width());
        if width > 1 && current.symbol().contains('\u{FE0F}') {
            let mut j = i + 1;
            let mut end = (i + width).min(len);
            while j < end {
                let w = usize::from(next[j].width()).max(1);
                if prev[j].symbol() != next[j].symbol() {
                    emit(j);
                }
                j += w;
                end = end.max(j).min(len);
            }
            i = end;
        } else if width > 1 {
            i += width;
        } else if previous_width > width
            && (previous.bg != Color::Reset || previous.modifier.intersects(VISIBLE_ON_BLANK))
        {
            let mut j = i + 1;
            let mut end = (i + previous_width).min(len);
            while j < end {
                emit(j);
                j += usize::from(next[j].width()).max(1);
                end = end.max(j).min(len);
            }
            i = end;
        } else {
            i += 1;
        }
    }
}

#[cfg(test)]
/// Copies the cells a flush from `prev` to `next` would send onto `screen`.
pub fn apply_changes(prev: &Buffer, next: &Buffer, screen: &mut Buffer) {
    let cells = next.content();
    let mut sent = Vec::new();
    changed_cells(prev.content(), cells, |i| sent.push(i));
    for i in sent {
        screen.content_mut()[i] = cells[i].clone();
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct Pen {
    fg: Color,
    bg: Color,
    modifier: Modifier,
}

const DEFAULT_PEN: Pen = Pen {
    fg: Color::Reset,
    bg: Color::Reset,
    modifier: Modifier::empty(),
};

fn encode_diff(prev: &Buffer, next: &Buffer, out: &mut Vec<u8>) {
    let area = next.area();
    if prev.area() != area {
        return;
    }
    let width = usize::from(area.width);
    let cells = next.content();
    let mut pen = DEFAULT_PEN;
    let mut cursor: Option<(u16, u16)> = None;
    changed_cells(prev.content(), cells, |i| {
        let x = area.x + (i % width) as u16;
        let y = area.y + (i / width) as u16;
        let cell = &cells[i];
        move_to(out, cursor, x, y);
        let want = Pen {
            fg: cell.fg,
            bg: cell.bg,
            modifier: cell.modifier,
        };
        if want != pen {
            set_pen(out, pen, want);
            pen = want;
        }
        out.extend_from_slice(cell.symbol().as_bytes());
        cursor = (cell.width() == 1).then_some((x + 1, y));
    });
    if pen != DEFAULT_PEN {
        out.extend_from_slice(b"\x1b[0m");
    }
}

fn push_num(out: &mut Vec<u8>, n: u16) {
    let mut digits = [0u8; 5];
    let mut i = digits.len();
    let mut n = n;
    loop {
        i -= 1;
        digits[i] = b'0' + (n % 10) as u8;
        n /= 10;
        if n == 0 {
            break;
        }
    }
    out.extend_from_slice(&digits[i..]);
}

fn move_to(out: &mut Vec<u8>, cursor: Option<(u16, u16)>, x: u16, y: u16) {
    match cursor {
        Some(at) if at == (x, y) => {}
        Some((cx, cy)) if cy == y && cx < x && x - cx < 100 => {
            out.extend_from_slice(b"\x1b[");
            if x - cx > 1 {
                push_num(out, x - cx);
            }
            out.push(b'C');
        }
        _ => {
            out.extend_from_slice(b"\x1b[");
            if (x, y) != (0, 0) {
                push_num(out, y + 1);
                if x != 0 {
                    out.push(b';');
                    push_num(out, x + 1);
                }
            }
            out.push(b'H');
        }
    }
}

const ATTRIBUTES: [(Modifier, u16, u16); 5] = [
    (Modifier::BOLD, 1, 22),
    (Modifier::DIM, 2, 22),
    (Modifier::ITALIC, 3, 23),
    (Modifier::UNDERLINED, 4, 24),
    (Modifier::REVERSED, 7, 27),
];

/// One SGR sequence taking the terminal from `from` to `to`.
fn set_pen(out: &mut Vec<u8>, from: Pen, to: Pen) {
    out.extend_from_slice(b"\x1b[");
    let mut first = true;
    let mut param = |out: &mut Vec<u8>, n: u16| {
        if !first {
            out.push(b';');
        }
        first = false;
        push_num(out, n);
    };
    let removed = from.modifier.difference(to.modifier);
    let mut kept = from.modifier;
    if removed.contains(Modifier::BOLD) || removed.contains(Modifier::DIM) {
        param(out, 22);
        kept = kept.difference(Modifier::BOLD.union(Modifier::DIM));
    }
    for (flag, _, off) in ATTRIBUTES {
        if off != 22 && removed.contains(flag) {
            param(out, off);
            kept = kept.difference(flag);
        }
    }
    for (flag, on, _) in ATTRIBUTES {
        if to.modifier.contains(flag) && !kept.contains(flag) {
            param(out, on);
        }
    }
    let mut color = |out: &mut Vec<u8>, c: Color, base: u16| match c {
        Color::Reset => param(out, base + 9),
        Color::Black => param(out, base),
        Color::Rgb(r, g, b) => {
            param(out, base + 8);
            for n in [2, u16::from(r), u16::from(g), u16::from(b)] {
                param(out, n);
            }
        }
    };
    if to.fg != from.fg {
        color(out, to.fg, 30);
    }
    if to.bg != from.bg {
        color(out, to.bg, 40);
    }
    out.push(b'm');
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::term::style::Style;

    fn frame(width: u16, height: u16, draw: impl FnOnce(&mut Buffer)) -> Buffer {
        let mut buf = Buffer::empty(Rect::new(0, 0, width, height));
        draw(&mut buf);
        buf
    }

    fn bytes(prev: &Buffer, next: &Buffer) -> String {
        let mut out = Vec::new();
        encode_diff(prev, next, &mut out);
        String::from_utf8(out).unwrap()
    }

    #[test]
    fn sends_only_changed_cells_with_minimal_moves() {
        let blank = frame(10, 3, |_| {});
        let next = frame(10, 3, |b| {
            b.set_stringn(2, 1, "ab", 10, Style::default());
            b.set_stringn(7, 1, "c", 10, Style::default());
        });
        assert_eq!(bytes(&blank, &next), "\x1b[2;3Hab\x1b[3Cc");
        assert_eq!(bytes(&next, &next), "");
    }

    #[test]
    fn coalesces_style_changes_into_one_sequence() {
        let blank = frame(4, 1, |_| {});
        let red = Style::default()
            .fg(Color::Rgb(255, 0, 0))
            .bg(Color::Black)
            .add_modifier(Modifier::BOLD);
        let next = frame(4, 1, |b| {
            b.set_stringn(0, 0, "xy", 4, red);
            b.set_stringn(2, 0, "z", 4, Style::default().fg(Color::Rgb(255, 0, 0)));
        });
        assert_eq!(
            bytes(&blank, &next),
            "\x1b[H\x1b[1;38;2;255;0;0;40mxy\x1b[22;49mz\x1b[0m"
        );
    }

    #[test]
    fn re_anchors_after_wide_cells() {
        let blank = frame(6, 1, |_| {});
        let next = frame(6, 1, |b| {
            b.set_stringn(0, 0, "東a", 6, Style::default());
        });
        assert_eq!(bytes(&blank, &next), "\x1b[H東\x1b[1;3Ha");
    }
}
