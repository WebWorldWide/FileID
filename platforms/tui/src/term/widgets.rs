//! The widgets the UI draws with: bordered blocks, paragraphs (truncated or word-wrapped),
//! selectable lists, a progress gauge, and a clear. Each paints into a [`Buffer`] exactly as
//! the widget library this replaced did, cell for cell.

use super::buffer::Buffer;
use super::layout::{Alignment, Rect};
use super::style::{Color, Style};
use super::text::{Line, Span, Text};
use super::unicode::{cluster_width, graphemes};

pub trait Widget {
    fn render(self, area: Rect, buf: &mut Buffer);
}

/// A frame being drawn: the whole terminal area and its buffer.
pub struct Frame<'a> {
    pub(super) buffer: &'a mut Buffer,
}

impl Frame<'_> {
    pub fn area(&self) -> Rect {
        self.buffer.area()
    }

    pub fn render_widget<W: Widget>(&mut self, widget: W, area: Rect) {
        widget.render(area, self.buffer);
    }

    pub fn render_stateful_widget(&mut self, list: List<'_>, area: Rect, state: &mut ListState) {
        list.render_with_state(area, self.buffer, state);
    }
}

fn indent_x(area: Rect, by: u16) -> Rect {
    Rect {
        x: area.x.saturating_add(by),
        width: area.width.saturating_sub(by),
        ..area
    }
}

/// A grapheme with the style it is drawn in and the columns it covers.
#[derive(Clone, Copy)]
struct Styled<'a> {
    symbol: &'a str,
    style: Style,
    width: u16,
}

impl Styled<'_> {
    fn is_whitespace(&self) -> bool {
        self.symbol == "\u{200b}"
            || self.symbol.chars().all(char::is_whitespace) && self.symbol != "\u{a0}"
    }
}

fn styled_graphemes<'a>(span: &'a Span<'_>) -> impl Iterator<Item = Styled<'a>> {
    let style = span.style;
    graphemes(&span.content)
        .filter(|g| !g.contains(char::is_control))
        .map(move |symbol| Styled {
            symbol,
            style,
            width: cluster_width(symbol),
        })
}

fn render_span(span: &Span<'_>, area: Rect, buf: &mut Buffer) {
    let area = area.intersection(buf.area());
    if area.is_empty() {
        return;
    }
    let (mut x, y) = (area.x, area.y);
    for (i, g) in styled_graphemes(span).enumerate() {
        let width = g.width;
        let next = x.saturating_add(width);
        if next > area.right() {
            break;
        }
        if i == 0 {
            buf[(x, y)].set_symbol(g.symbol).set_style(g.style);
        } else if x == area.x {
            buf[(x, y)].append_symbol(g.symbol).set_style(g.style);
        } else if width == 0 {
            buf[(x - 1, y)].append_symbol(g.symbol).set_style(g.style);
        } else {
            buf[(x, y)].set_symbol(g.symbol).set_style(g.style);
        }
        for hidden in x + 1..next {
            buf[(hidden, y)].reset();
        }
        x = next;
    }
}

/// A left-aligned line: spans are laid end to end by their string width, each clipped to the
/// area, so the line shows its leading part when it does not fit.
fn render_line(line: &Line<'_>, area: Rect, buf: &mut Buffer) {
    let mut area = Rect {
        height: 1,
        ..area.intersection(buf.area())
    };
    if area.is_empty() || line.width() == 0 {
        return;
    }
    for span in &line.spans {
        if area.is_empty() {
            break;
        }
        render_span(span, area, buf);
        area = indent_x(area, u16::try_from(span.width()).unwrap_or(u16::MAX));
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Borders(u8);

impl Borders {
    pub const TOP: Borders = Borders(1);
    pub const RIGHT: Borders = Borders(2);
    pub const BOTTOM: Borders = Borders(4);
    pub const LEFT: Borders = Borders(8);
    pub const ALL: Borders = Borders(15);

    const fn has(self, side: Borders) -> bool {
        self.0 & side.0 == side.0
    }
}

#[derive(Clone, Debug, Default)]
pub struct Block<'a> {
    borders: Borders,
    border_style: Style,
    style: Style,
    title: Option<Line<'a>>,
}

impl<'a> Block<'a> {
    pub fn borders(mut self, borders: Borders) -> Self {
        self.borders = borders;
        self
    }

    pub fn border_style(mut self, style: Style) -> Self {
        self.border_style = style;
        self
    }

    pub fn style(mut self, style: Style) -> Self {
        self.style = style;
        self
    }

    pub fn title(mut self, title: impl Into<Line<'a>>) -> Self {
        self.title = Some(title.into());
        self
    }

    pub fn inner(&self, area: Rect) -> Rect {
        let mut inner = area;
        if self.borders.has(Borders::LEFT) {
            inner.x = inner.x.saturating_add(1).min(inner.right());
            inner.width = inner.width.saturating_sub(1);
        }
        if self.borders.has(Borders::TOP) || self.title.is_some() {
            inner.y = inner.y.saturating_add(1).min(inner.bottom());
            inner.height = inner.height.saturating_sub(1);
        }
        if self.borders.has(Borders::RIGHT) {
            inner.width = inner.width.saturating_sub(1);
        }
        if self.borders.has(Borders::BOTTOM) {
            inner.height = inner.height.saturating_sub(1);
        }
        inner
    }

    fn draw(&self, area: Rect, buf: &mut Buffer) {
        let area = area.intersection(buf.area());
        if area.is_empty() {
            return;
        }
        buf.set_style(area, self.style);
        let (left, top) = (area.left(), area.top());
        let right = area.right() - 1;
        let bottom = area.bottom() - 1;
        let mut paint = |x: u16, y: u16, symbol: &str| {
            buf[(x, y)].set_symbol(symbol).set_style(self.border_style);
        };
        if self.borders.has(Borders::LEFT) {
            for y in top..=bottom {
                paint(left, y, "│");
            }
        }
        if self.borders.has(Borders::TOP) {
            for x in left..=right {
                paint(x, top, "─");
            }
        }
        if self.borders.has(Borders::RIGHT) {
            for y in top..=bottom {
                paint(right, y, "│");
            }
        }
        if self.borders.has(Borders::BOTTOM) {
            for x in left..=right {
                paint(x, bottom, "─");
            }
        }
        for (corner, x, y, symbol) in [
            (
                Borders(Borders::RIGHT.0 | Borders::BOTTOM.0),
                right,
                bottom,
                "┘",
            ),
            (Borders(Borders::RIGHT.0 | Borders::TOP.0), right, top, "┐"),
            (
                Borders(Borders::LEFT.0 | Borders::BOTTOM.0),
                left,
                bottom,
                "└",
            ),
            (Borders(Borders::LEFT.0 | Borders::TOP.0), left, top, "┌"),
        ] {
            if self.borders.has(corner) {
                paint(x, y, symbol);
            }
        }
        if let Some(title) = &self.title {
            let left_border = u16::from(self.borders.has(Borders::LEFT));
            let right_border = u16::from(self.borders.has(Borders::RIGHT));
            let titles = Rect {
                x: left.saturating_add(left_border),
                y: top,
                width: area.width.saturating_sub(left_border + right_border),
                height: 1,
            };
            if !titles.is_empty() {
                let width = u16::try_from(title.width()).unwrap_or(u16::MAX);
                let title_area = Rect {
                    width: width.min(titles.width),
                    ..titles
                };
                render_line(title, title_area, buf);
            }
        }
    }
}

impl Widget for Block<'_> {
    fn render(self, area: Rect, buf: &mut Buffer) {
        self.draw(area, buf);
    }
}

impl Widget for &Block<'_> {
    fn render(self, area: Rect, buf: &mut Buffer) {
        self.draw(area, buf);
    }
}

pub struct Clear;

impl Widget for Clear {
    fn render(self, area: Rect, buf: &mut Buffer) {
        let area = area.intersection(buf.area());
        for y in area.top()..area.bottom() {
            for x in area.left()..area.right() {
                buf[(x, y)].reset();
            }
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Wrap {
    pub trim: bool,
}

pub struct Paragraph<'a> {
    text: Text<'a>,
    block: Option<Block<'a>>,
    style: Style,
    wrap: Option<Wrap>,
    alignment: Alignment,
}

impl<'a> Paragraph<'a> {
    pub fn new(text: impl Into<Text<'a>>) -> Self {
        Paragraph {
            text: text.into(),
            block: None,
            style: Style::default(),
            wrap: None,
            alignment: Alignment::Left,
        }
    }

    pub fn block(mut self, block: Block<'a>) -> Self {
        self.block = Some(block);
        self
    }

    pub fn style(mut self, style: Style) -> Self {
        self.style = style;
        self
    }

    pub fn wrap(mut self, wrap: Wrap) -> Self {
        self.wrap = Some(wrap);
        self
    }

    pub fn alignment(mut self, alignment: Alignment) -> Self {
        self.alignment = alignment;
        self
    }
}

impl Widget for Paragraph<'_> {
    fn render(self, area: Rect, buf: &mut Buffer) {
        let area = area.intersection(buf.area());
        buf.set_style(area, self.style);
        let inner = match &self.block {
            Some(block) => {
                block.draw(area, buf);
                block.inner(area)
            }
            None => area,
        };
        if inner.is_empty() {
            return;
        }
        buf.set_style(inner, self.style);
        let lines = self.text.lines.iter().map(|line| {
            line.spans
                .iter()
                .flat_map(styled_graphemes)
                .collect::<Vec<_>>()
        });
        let mut y = 0;
        let mut emit = |graphemes: &[Styled<'_>], width: u16| {
            let mut x = match self.alignment {
                Alignment::Right => inner.width.saturating_sub(width),
                Alignment::Left => 0,
            };
            for g in graphemes.iter().filter(|g| g.width > 0) {
                buf[(inner.left() + x, inner.top() + y)]
                    .set_symbol(g.symbol)
                    .set_style(g.style);
                x += g.width;
            }
            y += 1;
            y < inner.height
        };
        match self.wrap {
            Some(Wrap { trim }) => {
                let mut wrapper = WordWrapper::new(inner.width, trim);
                for line in lines {
                    for wrapped in wrapper.wrap(line) {
                        let width = wrapped.iter().map(|g| g.width).sum();
                        if !emit(&wrapped, width) {
                            return;
                        }
                    }
                }
            }
            None => {
                for line in lines {
                    let mut kept = Vec::with_capacity(line.len());
                    let mut width = 0u16;
                    for g in line {
                        if g.width > inner.width {
                            continue;
                        }
                        if width + g.width > inner.width {
                            break;
                        }
                        width += g.width;
                        kept.push(g);
                    }
                    if !emit(&kept, width) {
                        return;
                    }
                }
            }
        }
    }
}

/// Word wrapping: breaks lines at whitespace, splits words longer than the width, and with
/// `trim` drops the whitespace a break lands on.
struct WordWrapper {
    max: u16,
    trim: bool,
}

impl WordWrapper {
    fn new(max: u16, trim: bool) -> Self {
        WordWrapper { max, trim }
    }

    fn wrap<'a>(&mut self, line: Vec<Styled<'a>>) -> Vec<Vec<Styled<'a>>> {
        let (max, trim) = (self.max, self.trim);
        let mut out: Vec<Vec<Styled<'a>>> = Vec::new();
        let mut pending_line: Vec<Styled<'a>> = Vec::new();
        let mut pending_word: Vec<Styled<'a>> = Vec::new();
        let mut pending_space: std::collections::VecDeque<Styled<'a>> =
            std::collections::VecDeque::new();
        let (mut line_w, mut word_w, mut space_w) = (0u16, 0u16, 0u16);
        let mut after_word = false;

        for g in line {
            let is_space = g.is_whitespace();
            let w = g.width;
            if w > max {
                continue;
            }
            let word_found = after_word && is_space;
            let empty_line = pending_line.is_empty();
            let trimmed_overflow = empty_line && trim && word_w + w > max;
            let space_overflow = empty_line && trim && space_w + w > max;
            let untrimmed_overflow = empty_line && !trim && word_w + space_w + w > max;
            if word_found || trimmed_overflow || space_overflow || untrimmed_overflow {
                if !pending_line.is_empty() || !trim {
                    pending_line.extend(pending_space.drain(..));
                    line_w += space_w;
                }
                pending_line.append(&mut pending_word);
                line_w += word_w;
                pending_space.clear();
                space_w = 0;
                word_w = 0;
            }
            let line_full = line_w >= max;
            let word_overflow = w > 0 && line_w + space_w + word_w >= max;
            if line_full || word_overflow {
                let mut remaining = max.saturating_sub(line_w);
                out.push(std::mem::take(&mut pending_line));
                line_w = 0;
                while let Some(front) = pending_space.front() {
                    let fw = front.width;
                    if fw > remaining {
                        break;
                    }
                    space_w -= fw;
                    remaining -= fw;
                    pending_space.pop_front();
                }
                if is_space && pending_space.is_empty() {
                    continue;
                }
            }
            if is_space {
                space_w += w;
                pending_space.push_back(g);
            } else {
                word_w += w;
                pending_word.push(g);
            }
            after_word = !is_space;
        }

        if pending_line.is_empty() && pending_word.is_empty() && !pending_space.is_empty() && trim {
            out.push(Vec::new());
        }
        if !pending_line.is_empty() || !trim {
            pending_line.extend(pending_space.drain(..));
        }
        pending_line.append(&mut pending_word);
        if !pending_line.is_empty() {
            out.push(pending_line);
        }
        if out.is_empty() {
            out.push(Vec::new());
        }
        out
    }
}

pub struct ListItem<'a> {
    line: Line<'a>,
}

impl<'a> ListItem<'a> {
    pub fn new(line: Line<'a>) -> Self {
        ListItem { line }
    }
}

#[derive(Debug, Default)]
pub struct ListState {
    selected: Option<usize>,
    offset: usize,
}

impl ListState {
    pub fn select(&mut self, index: Option<usize>) {
        self.selected = index;
        if index.is_none() {
            self.offset = 0;
        }
    }
}

pub struct List<'a> {
    items: Vec<ListItem<'a>>,
    block: Option<Block<'a>>,
    highlight_style: Style,
}

impl<'a> List<'a> {
    pub fn new(items: Vec<ListItem<'a>>) -> Self {
        List {
            items,
            block: None,
            highlight_style: Style::default(),
        }
    }

    pub fn block(mut self, block: Block<'a>) -> Self {
        self.block = Some(block);
        self
    }

    pub fn highlight_style(mut self, style: Style) -> Self {
        self.highlight_style = style;
        self
    }

    fn render_with_state(self, area: Rect, buf: &mut Buffer, state: &mut ListState) {
        let list_area = match &self.block {
            Some(block) => {
                block.draw(area, buf);
                block.inner(area)
            }
            None => area,
        };
        if list_area.is_empty() {
            return;
        }
        let len = self.items.len();
        if len == 0 {
            state.select(None);
            return;
        }
        if state.selected.is_some_and(|s| s >= len) {
            state.select(Some(len - 1));
        }
        let height = usize::from(list_area.height);
        let mut first = state.offset.min(len - 1);
        let mut last = first + height.min(len - first);
        let target = state.selected.map_or(first, |s| s.min(len - 1));
        while target >= last {
            last += 1;
            if last - first > height {
                first += 1;
            }
        }
        while target < first {
            first -= 1;
            if last - first > height {
                last -= 1;
            }
        }
        state.offset = first;
        for (row, i) in (first..last).enumerate() {
            let row_area = Rect::new(list_area.x, list_area.y + row as u16, list_area.width, 1);
            let line_area = row_area.intersection(buf.area());
            if !line_area.is_empty() {
                render_line(&self.items[i].line, line_area, buf);
            }
            if state.selected == Some(i) {
                buf.set_style(row_area, self.highlight_style);
            }
        }
    }
}

pub struct Gauge<'a> {
    gauge_style: Style,
    ratio: f64,
    label: Option<Span<'a>>,
}

impl Default for Gauge<'_> {
    fn default() -> Self {
        Gauge {
            gauge_style: Style::default(),
            ratio: 0.0,
            label: None,
        }
    }
}

impl<'a> Gauge<'a> {
    pub fn gauge_style(mut self, style: Style) -> Self {
        self.gauge_style = style;
        self
    }

    /// # Panics
    /// If `percent` is over 100.
    pub fn percent(mut self, percent: u16) -> Self {
        assert!(percent <= 100, "percentage over 100");
        self.ratio = f64::from(percent) / 100.0;
        self
    }

    pub fn label(mut self, label: Span<'a>) -> Self {
        self.label = Some(label);
        self
    }
}

impl Widget for Gauge<'_> {
    fn render(self, area: Rect, buf: &mut Buffer) {
        if area.is_empty() {
            return;
        }
        buf.set_style(area, self.gauge_style);
        let default_label;
        let label = match &self.label {
            Some(label) => label,
            None => {
                default_label = Span::raw(format!("{}%", (self.ratio * 100.0).round()));
                &default_label
            }
        };
        let label_width = area
            .width
            .min(u16::try_from(label.width()).unwrap_or(u16::MAX));
        let label_col = area.left() + (area.width - label_width) / 2;
        let label_row = area.top() + area.height / 2;
        let end = area.left() + (f64::from(area.width) * self.ratio).round() as u16;
        let fill = self.gauge_style.fg.unwrap_or(Color::Reset);
        let track = self.gauge_style.bg.unwrap_or(Color::Reset);
        for y in area.top()..area.bottom() {
            for x in area.left()..end {
                let cell = &mut buf[(x, y)];
                if x < label_col || x > label_col + label_width || y != label_row {
                    cell.set_symbol("█");
                    cell.fg = fill;
                    cell.bg = track;
                } else {
                    cell.set_symbol(" ");
                    cell.fg = track;
                    cell.bg = fill;
                }
            }
        }
        buf.set_span(label_col, label_row, label, label_width);
    }
}
