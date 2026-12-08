//! Rectangles and the one-dimensional splits the UI is built from.
//!
//! A split honours, in priority order: every `Min` floor, every `Length`, every `Percentage`,
//! then gives what is left to the `Min` segments (or leaves it unused after the last segment).
//! Sizes are worked in hundredths of a cell so percentages round exactly as the solver this
//! replaced did. When the area is too small for the `Length`s, the shortfall goes where it
//! keeps neighbouring segments closest in size, later segments first on a tie.

use std::ops::Deref;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Rect {
    pub x: u16,
    pub y: u16,
    pub width: u16,
    pub height: u16,
}

impl Rect {
    pub const fn new(x: u16, y: u16, width: u16, height: u16) -> Rect {
        Rect {
            x,
            y,
            width,
            height,
        }
    }

    pub const fn area(self) -> u32 {
        self.width as u32 * self.height as u32
    }

    pub const fn is_empty(self) -> bool {
        self.width == 0 || self.height == 0
    }

    pub const fn left(self) -> u16 {
        self.x
    }

    pub const fn right(self) -> u16 {
        self.x.saturating_add(self.width)
    }

    pub const fn top(self) -> u16 {
        self.y
    }

    pub const fn bottom(self) -> u16 {
        self.y.saturating_add(self.height)
    }

    pub fn intersection(self, other: Rect) -> Rect {
        let x1 = self.x.max(other.x);
        let y1 = self.y.max(other.y);
        let x2 = self.right().min(other.right());
        let y2 = self.bottom().min(other.bottom());
        Rect {
            x: x1,
            y: y1,
            width: x2.saturating_sub(x1),
            height: y2.saturating_sub(y1),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Constraint {
    Length(u16),
    Min(u16),
    Percentage(u16),
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Alignment {
    #[default]
    Left,
    Right,
}

const MAX_PARTS: usize = 8;

/// The rectangles of one split, in constraint order.
#[derive(Clone, Copy, Debug)]
pub struct Rects {
    len: usize,
    items: [Rect; MAX_PARTS],
}

impl Deref for Rects {
    type Target = [Rect];

    fn deref(&self) -> &[Rect] {
        &self.items[..self.len]
    }
}

pub struct Layout<C> {
    vertical: bool,
    constraints: C,
}

impl<C: AsRef<[Constraint]>> Layout<C> {
    pub fn vertical(constraints: C) -> Self {
        Layout {
            vertical: true,
            constraints,
        }
    }

    pub fn horizontal(constraints: C) -> Self {
        Layout {
            vertical: false,
            constraints,
        }
    }

    pub fn split(&self, area: Rect) -> Rects {
        split(self.vertical, self.constraints.as_ref(), area)
    }
}

/// Splits `area` along one axis; `constraints` may hold at most eight entries.
pub fn split(vertical: bool, constraints: &[Constraint], area: Rect) -> Rects {
    assert!(constraints.len() <= MAX_PARTS, "at most {MAX_PARTS} parts");
    let (origin, size) = if vertical {
        (area.y, area.height)
    } else {
        (area.x, area.width)
    };
    let sizes = allocate(constraints, size);
    let mut out = Rects {
        len: constraints.len(),
        items: [Rect::default(); MAX_PARTS],
    };
    let mut cursor = i64::from(origin) * 100;
    for (i, &units) in sizes[..constraints.len()].iter().enumerate() {
        let start = round_cell(cursor);
        cursor += units;
        let len = round_cell(cursor).saturating_sub(start);
        out.items[i] = if vertical {
            Rect::new(area.x, start, area.width, len)
        } else {
            Rect::new(start, area.y, len, area.height)
        };
    }
    out
}

fn round_cell(units: i64) -> u16 {
    u16::try_from((units + 50) / 100).unwrap_or(u16::MAX)
}

/// Segment sizes in hundredths of a cell.
fn allocate(constraints: &[Constraint], size: u16) -> [i64; MAX_PARTS] {
    let mut sizes = [0i64; MAX_PARTS];
    let mut free = i64::from(size) * 100;

    let floors: i64 = constraints
        .iter()
        .map(|c| match c {
            Constraint::Min(m) => i64::from(*m) * 100,
            _ => 0,
        })
        .sum();
    for (i, c) in constraints.iter().enumerate() {
        if let Constraint::Min(m) = c {
            let take = (i64::from(*m) * 100).min(free);
            sizes[i] = take;
            free -= take;
        }
    }
    if floors >= i64::from(size) * 100 {
        return sizes;
    }

    let wanted: i64 = constraints
        .iter()
        .map(|c| match c {
            Constraint::Length(l) => i64::from(*l) * 100,
            _ => 0,
        })
        .sum();
    if wanted <= free {
        for (i, c) in constraints.iter().enumerate() {
            if let Constraint::Length(l) = c {
                sizes[i] = i64::from(*l) * 100;
            }
        }
        free -= wanted;
    } else {
        share_shortfall(constraints, &mut sizes, free / 100);
        return sizes;
    }

    for (i, c) in constraints.iter().enumerate() {
        if let Constraint::Percentage(p) = c {
            let take = (i64::from(*p) * i64::from(size)).min(free);
            sizes[i] = take;
            free -= take;
        }
    }

    let mins: Vec<usize> = constraints
        .iter()
        .enumerate()
        .filter(|(_, c)| matches!(c, Constraint::Min(_)))
        .map(|(i, _)| i)
        .collect();
    if !mins.is_empty() {
        let each = free / mins.len() as i64;
        let mut extra = free - each * mins.len() as i64;
        for i in mins {
            let bonus = extra.min(1);
            sizes[i] += each + bonus;
            extra -= bonus;
        }
    }
    sizes
}

/// Shares `cells` whole cells among the `Length` segments when they do not all fit, keeping
/// adjacent segments as close in size as possible (ties favour later segments).
fn share_shortfall(constraints: &[Constraint], sizes: &mut [i64; MAX_PARTS], cells: i64) {
    let n = constraints.len();
    let budget = usize::try_from(cells).unwrap_or(0);
    let options = |i: usize| -> (usize, usize) {
        match constraints[i] {
            Constraint::Length(l) => (0, usize::from(l).min(budget)),
            _ => {
                let fixed = usize::try_from(sizes[i] / 100).unwrap_or(0);
                (fixed, fixed)
            }
        }
    };
    if budget > 64 {
        let mut left = budget;
        for (i, c) in constraints.iter().enumerate() {
            if let Constraint::Length(l) = c {
                let take = usize::from(*l).min(left);
                sizes[i] = take as i64 * 100;
                left -= take;
            }
        }
        return;
    }
    const INF: u32 = u32::MAX;
    let top = (0..n).map(|i| options(i).1).max().unwrap_or(0).max(budget);
    let spend = |i: usize, v: usize| -> usize {
        if matches!(constraints[i], Constraint::Length(_)) {
            v
        } else {
            0
        }
    };
    // cost[i][used][value]: cheapest prefix ending with segment i at `value`, `used` cells spent.
    let mut cost = vec![vec![vec![INF; top + 1]; budget + 1]; n];
    let (lo, hi) = options(0);
    for v in lo..=hi {
        if spend(0, v) <= budget {
            cost[0][spend(0, v)][v] = 0;
        }
    }
    for i in 1..n {
        let (lo, hi) = options(i);
        for used in 0..=budget {
            for pv in 0..=top {
                let base = cost[i - 1][used][pv];
                if base == INF {
                    continue;
                }
                for v in lo..=hi {
                    let step = base + pv.abs_diff(v) as u32;
                    if let Some(slot) = cost[i].get_mut(used + spend(i, v)).map(|r| &mut r[v]) {
                        *slot = (*slot).min(step);
                    }
                }
            }
        }
    }
    let mut used = budget;
    let mut value = (0..=top)
        .rev()
        .min_by_key(|&v| cost[n - 1][budget][v])
        .unwrap_or(0);
    for i in (0..n).rev() {
        if matches!(constraints[i], Constraint::Length(_)) {
            sizes[i] = value as i64 * 100;
        }
        if i == 0 {
            break;
        }
        let here = cost[i][used][value];
        let before = used - spend(i, value);
        value = (0..=top)
            .rev()
            .find(|&pv| {
                let c = cost[i - 1][before][pv];
                c != INF && c + pv.abs_diff(value) as u32 == here
            })
            .unwrap_or(0);
        used = before;
    }
}

#[cfg(test)]
mod tests {
    use super::Constraint::{Length, Min, Percentage};
    use super::*;

    fn heights(constraints: &[Constraint], n: u16) -> Vec<u16> {
        let r = split(true, constraints, Rect::new(0, 0, 10, n));
        (0..r.len()).map(|i| r[i].height).collect()
    }

    #[test]
    fn lengths_then_min_takes_the_rest() {
        assert_eq!(
            heights(&[Length(2), Min(0), Length(1), Length(1)], 24),
            [2, 20, 1, 1]
        );
        assert_eq!(heights(&[Length(1), Length(1)], 5), [1, 1]);
    }

    #[test]
    fn percentages_round_half_away_from_zero() {
        let r = split(
            false,
            &[Percentage(55), Percentage(45)],
            Rect::new(0, 0, 10, 1),
        );
        assert_eq!((r[0].width, r[1].x, r[1].width), (6, 6, 4));
    }

    #[test]
    fn shortfall_keeps_every_segment_inside_the_area() {
        for n in 0..12 {
            let h = heights(&[Length(1), Length(2), Min(3), Length(7), Length(1)], n);
            assert_eq!(h.iter().sum::<u16>(), n);
            assert_eq!(h[2], n.min(3));
        }
        assert_eq!(
            heights(&[Length(2), Min(0), Length(1), Length(1)], 3),
            [1, 0, 1, 1]
        );
        assert_eq!(
            heights(&[Length(2), Min(0), Length(1), Length(1)], 2),
            [0, 0, 1, 1]
        );
    }
}
