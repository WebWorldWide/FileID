//! Turns positioned text chunks into reading-order text.

use crate::bidi;
use crate::content::Chunk;
use crate::normalize;

const MAX_COLUMN_DEPTH: usize = 2;
const BIN_WIDTH: f64 = 2.0;

#[derive(Debug, Clone, PartialEq)]
pub struct Line {
    pub y: f64,
    pub size: f64,
    pub text: String,
}

/// Lays out chunks that share one upright frame.
pub fn layout(chunks: &[Chunk]) -> String {
    let mut lines = layout_lines(chunks, 0);
    if lines.iter().any(|l| !l.text.is_ascii()) {
        let base = bidi::base_of(chunks.iter().map(|c| c.text.as_str()));
        for line in &mut lines {
            if !line.text.is_ascii() {
                line.text = bidi::visual_to_logical(&line.text, base);
            }
        }
    }
    render(&lines)
}

/// Splits chunks by writing direction and lays each group out in its own frame, biggest group first.
pub fn layout_all(chunks: Vec<Chunk>) -> String {
    let mut groups: [Vec<Chunk>; 4] = Default::default();
    for chunk in chunks {
        groups[usize::from(chunk.direction & 3)].push(chunk);
    }
    let mut order: Vec<usize> = (0..4).filter(|&i| !groups[i].is_empty()).collect();
    order.sort_by_key(|&i| std::cmp::Reverse(groups[i].len()));
    let parts: Vec<String> = order
        .into_iter()
        .map(|i| layout(&groups[i]))
        .filter(|t| !t.is_empty())
        .collect();
    parts.join("\n\n")
}

pub fn render(lines: &[Line]) -> String {
    let mut out = String::new();
    let mut previous: Option<&Line> = None;
    for line in lines {
        if let Some(prev) = previous {
            out.push('\n');
            if prev.y - line.y > 1.8 * line.size.max(prev.size) && prev.y > line.y {
                out.push('\n');
            }
        }
        out.push_str(&line.text);
        previous = Some(line);
    }
    out
}

fn layout_lines(chunks: &[Chunk], depth: usize) -> Vec<Line> {
    if depth < MAX_COLUMN_DEPTH
        && let Some((gutter_lo, gutter_hi)) = find_gutter(chunks)
    {
        return layout_columns(chunks, gutter_lo, gutter_hi, depth);
    }
    group_lines(chunks)
}

struct Row<'a> {
    y: f64,
    size: f64,
    chunks: Vec<&'a Chunk>,
}

fn rows(chunks: &[Chunk]) -> Vec<Row<'_>> {
    let mut order: Vec<&Chunk> = chunks.iter().collect();
    order.sort_by(|a, b| b.y.total_cmp(&a.y));
    let mut rows: Vec<Row<'_>> = Vec::new();
    for chunk in order {
        match rows.last_mut() {
            Some(row) if (row.y - chunk.y).abs() <= 0.5 * row.size.max(chunk.size) => {
                row.size = row.size.max(chunk.size);
                row.chunks.push(chunk);
            }
            _ => rows.push(Row {
                y: chunk.y,
                size: chunk.size,
                chunks: vec![chunk],
            }),
        }
    }
    rows
}

fn group_lines(chunks: &[Chunk]) -> Vec<Line> {
    rows(chunks)
        .into_iter()
        .map(|mut row| {
            order_left_to_right(&mut row.chunks);
            Line {
                y: row.y,
                size: row.size,
                text: join_row(&row.chunks),
            }
        })
        .filter(|line| !line.text.trim().is_empty())
        .collect()
}

fn is_mark_only(chunk: &Chunk) -> bool {
    !chunk.text.is_empty() && chunk.text.chars().all(normalize::is_nonspacing_mark)
}

/// Sorts by x, then moves an accent drawn just left of its letter behind the letter.
fn order_left_to_right(chunks: &mut [&Chunk]) {
    chunks.sort_by(|a, b| a.x.total_cmp(&b.x));
    for i in 0..chunks.len().saturating_sub(1) {
        let (mark, base) = (chunks[i], chunks[i + 1]);
        if is_mark_only(mark) && !is_mark_only(base) && base.x - mark.x <= 0.6 * mark.size {
            chunks.swap(i, i + 1);
        }
    }
}

fn join_row(chunks: &[&Chunk]) -> String {
    let mut out = String::new();
    let mut previous: Option<&Chunk> = None;
    for chunk in chunks {
        if let Some(prev) = previous {
            let gap = chunk.x - prev.end_x;
            let needs_space =
                gap > 0.2 * chunk.size.min(prev.size).max(1.0) && !is_mark_only(chunk);
            if needs_space && !out.ends_with(' ') && !chunk.text.starts_with(' ') {
                out.push(' ');
            }
        }
        out.push_str(&chunk.text);
        previous = Some(chunk);
    }
    out.trim().to_string()
}

fn find_gutter(chunks: &[Chunk]) -> Option<(f64, f64)> {
    if chunks.len() < 8 {
        return None;
    }
    let min_x = chunks.iter().map(|c| c.x).fold(f64::INFINITY, f64::min);
    let max_x = chunks
        .iter()
        .map(|c| c.end_x.max(c.x))
        .fold(f64::NEG_INFINITY, f64::max);
    let width = max_x - min_x;
    if !width.is_finite() || !(200.0..=20_000.0).contains(&width) {
        return None;
    }
    let bins = (width / BIN_WIDTH).ceil() as usize + 1;
    let mut coverage = vec![0u32; bins];
    for c in chunks {
        let lo = ((c.x - min_x) / BIN_WIDTH).max(0.0) as usize;
        let hi = (((c.end_x.max(c.x)) - min_x) / BIN_WIDTH) as usize;
        for slot in coverage.iter_mut().take(hi + 1).skip(lo) {
            *slot += 1;
        }
    }
    let mut sizes: Vec<f64> = chunks.iter().map(|c| c.size).collect();
    sizes.sort_by(f64::total_cmp);
    let median = sizes[sizes.len() / 2].max(4.0);
    let min_run = ((1.5 * median) / BIN_WIDTH).ceil() as usize;
    let sparse = (rows(chunks).len() as u32 / 25).max(2);
    let mut best: Option<(usize, usize)> = None;
    let mut i = 0;
    while i < bins {
        if coverage[i] > sparse {
            i += 1;
            continue;
        }
        let start = i;
        while i < bins && coverage[i] <= sparse {
            i += 1;
        }
        let run = (start, i);
        let inside = start > bins / 7 && i < bins - bins / 7;
        if inside && i - start >= min_run && best.is_none_or(|(s, e)| i - start > e - s) {
            best = Some(run);
        }
    }
    let (start, end) = best?;
    let lo = min_x + start as f64 * BIN_WIDTH;
    let hi = min_x + end as f64 * BIN_WIDTH;
    let centre = (lo + hi) / 2.0;
    let left = chunks.iter().filter(|c| c.x < centre).count();
    let right = chunks.len() - left;
    (left * 4 >= chunks.len() && right * 4 >= chunks.len()).then_some((lo, hi))
}

fn layout_columns(chunks: &[Chunk], lo: f64, hi: f64, depth: usize) -> Vec<Line> {
    let crosses = |c: &Chunk| c.x < lo && c.end_x > hi;
    let mut out: Vec<Line> = Vec::new();
    let mut left: Vec<Chunk> = Vec::new();
    let mut right: Vec<Chunk> = Vec::new();
    let flush = |left: &mut Vec<Chunk>, right: &mut Vec<Chunk>, out: &mut Vec<Line>| {
        out.extend(layout_lines(left, depth + 1));
        out.extend(layout_lines(right, depth + 1));
        left.clear();
        right.clear();
    };
    let centre = (lo + hi) / 2.0;
    for row in rows(chunks) {
        if row.chunks.iter().any(|c| crosses(c)) {
            flush(&mut left, &mut right, &mut out);
            let mut sorted = row.chunks.clone();
            order_left_to_right(&mut sorted);
            out.push(Line {
                y: row.y,
                size: row.size,
                text: join_row(&sorted),
            });
            continue;
        }
        for chunk in row.chunks {
            if chunk.x < centre {
                left.push(chunk.clone())
            } else {
                right.push(chunk.clone())
            }
        }
    }
    flush(&mut left, &mut right, &mut out);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chunk(x: f64, y: f64, text: &str) -> Chunk {
        Chunk {
            x,
            y,
            end_x: x + text.len() as f64 * 5.0,
            size: 10.0,
            direction: 0,
            text: text.into(),
        }
    }

    #[test]
    fn same_baseline_chunks_join_with_a_space_only_for_gaps() {
        let chunks = [
            chunk(0.0, 100.0, "Hel"),
            chunk(15.0, 100.0, "lo"),
            chunk(40.0, 100.0, "there"),
        ];
        assert_eq!(layout(&chunks), "Hello there");
    }

    #[test]
    fn lines_run_top_to_bottom_and_paragraphs_break_on_big_gaps() {
        let chunks = [
            chunk(0.0, 700.0, "one"),
            chunk(0.0, 688.0, "two"),
            chunk(0.0, 640.0, "three"),
        ];
        assert_eq!(layout(&chunks), "one\ntwo\n\nthree");
    }

    #[test]
    fn content_order_does_not_matter_within_a_line() {
        let chunks = [chunk(100.0, 50.0, "world"), chunk(0.0, 50.0, "hello")];
        assert_eq!(layout(&chunks), "hello world");
    }

    #[test]
    fn superscripts_stay_on_their_line() {
        let mut sup = chunk(30.0, 104.0, "2");
        sup.size = 6.0;
        let chunks = [chunk(0.0, 100.0, "x"), sup, chunk(36.0, 100.0, "= 4")];
        assert_eq!(layout(&chunks).lines().count(), 1);
    }

    #[test]
    fn two_columns_read_left_then_right() {
        let mut chunks = Vec::new();
        for row in 0..10 {
            let y = 700.0 - row as f64 * 12.0;
            chunks.push(chunk(50.0, y, &format!("L{row} left text here")));
            chunks.push(chunk(320.0, y, &format!("R{row} right text here")));
        }
        let text = layout(&chunks);
        let first_right = text.find("R0").unwrap();
        let last_left = text.find("L9").unwrap();
        assert!(last_left < first_right, "{text}");
    }

    #[test]
    fn full_width_title_stays_above_the_columns() {
        let mut chunks = vec![chunk(50.0, 760.0, &"T".repeat(100))];
        for row in 0..10 {
            let y = 700.0 - row as f64 * 12.0;
            chunks.push(chunk(50.0, y, &format!("L{row} left text here")));
            chunks.push(chunk(320.0, y, &format!("R{row} right text here")));
        }
        let text = layout(&chunks);
        assert!(text.starts_with("TTTT"));
        assert!(text.find("L9").unwrap() < text.find("R0").unwrap());
    }

    #[test]
    fn single_column_is_not_split() {
        let chunks: Vec<Chunk> = (0..12)
            .map(|r| chunk(50.0, 700.0 - r as f64 * 12.0, &"word ".repeat(50)))
            .collect();
        assert_eq!(layout(&chunks).lines().count(), 12);
    }

    #[test]
    fn single_column_with_a_few_gaps_between_many_small_chunks_is_not_split() {
        let mut chunks = Vec::new();
        for row in 0..55 {
            for index in 0..24 {
                let x = 40.0 + f64::from(index) * 21.6;
                if row < 5 && (280.0..340.0).contains(&x) {
                    continue;
                }
                chunks.push(Chunk {
                    x,
                    y: 700.0 - f64::from(row) * 12.0,
                    end_x: x + 21.5,
                    size: 10.0,
                    direction: 0,
                    text: "a".into(),
                });
            }
        }
        assert_eq!(layout(&chunks).lines().count(), 55);
    }

    #[test]
    fn right_to_left_lines_come_out_in_logical_order() {
        let visual_a = "\u{5dd}\u{5d5}\u{5dc}\u{5e9}";
        let visual_b = "\u{5d1}\u{5d0}";
        let chunks = [
            chunk(0.0, 100.0, visual_b),
            chunk(30.0, 100.0, visual_a),
            chunk(0.0, 88.0, "Latin line"),
        ];
        assert_eq!(
            layout(&chunks),
            "\u{5e9}\u{5dc}\u{5d5}\u{5dd} \u{5d0}\u{5d1}\nLatin line"
        );
    }

    #[test]
    fn a_separately_drawn_accent_attaches_to_its_letter() {
        let mut accent = chunk(10.0, 100.0, "\u{301}");
        accent.end_x = accent.x;
        let chunks = [chunk(0.0, 100.0, "e"), accent];
        assert_eq!(layout(&chunks), "e\u{301}");
    }

    #[test]
    fn an_accent_drawn_before_its_letter_moves_after_it() {
        let mut accent = chunk(4.0, 100.0, "\u{301}");
        accent.end_x = accent.x;
        let chunks = [accent, chunk(5.0, 100.0, "e"), chunk(40.0, 100.0, "x")];
        assert_eq!(layout(&chunks), "e\u{301} x");
    }

    #[test]
    fn empty_input_is_empty_text() {
        assert_eq!(layout(&[]), "");
        assert_eq!(layout_all(Vec::new()), "");
    }

    #[test]
    fn rotated_groups_are_laid_out_separately() {
        let mut side = chunk(0.0, 100.0, "side");
        side.direction = 1;
        let chunks = vec![chunk(0.0, 100.0, "main"), chunk(0.0, 90.0, "text"), side];
        assert_eq!(layout_all(chunks), "main\ntext\n\nside");
    }
}
