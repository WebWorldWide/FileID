//! Puts a line of text that was read in visual (left to right) order into logical reading order.
//!
//! PDF shows right-to-left scripts in visual order. This is the part of the Unicode Bidirectional
//! Algorithm (UAX #9) needed for extraction without explicit embeddings: weak and neutral types are
//! resolved, levels assigned, and rule L2 is applied in reverse.

use crate::unicode_tables::{BIDI_CLASSES, BidiClass, MIRRORED};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Base {
    LeftToRight,
    RightToLeft,
}

pub fn class_of(c: char) -> BidiClass {
    if c.is_ascii() {
        return ascii_class(c);
    }
    match BIDI_CLASSES.binary_search_by(|&(lo, hi, _)| {
        if hi < c {
            std::cmp::Ordering::Less
        } else if lo > c {
            std::cmp::Ordering::Greater
        } else {
            std::cmp::Ordering::Equal
        }
    }) {
        Ok(i) => BIDI_CLASSES[i].2,
        Err(_) => BidiClass::LeftToRight,
    }
}

fn ascii_class(c: char) -> BidiClass {
    match c {
        '0'..='9' => BidiClass::EuropeanNumber,
        '+' | '-' => BidiClass::EuropeanSeparator,
        '#' | '$' | '%' => BidiClass::EuropeanTerminator,
        ',' | '.' | '/' | ':' => BidiClass::CommonSeparator,
        '\t' | '\u{b}' | '\u{1f}' => BidiClass::SegmentSeparator,
        '\n' | '\r' | '\u{1c}'..='\u{1e}' => BidiClass::ParagraphSeparator,
        ' ' | '\u{c}' => BidiClass::WhiteSpace,
        'A'..='Z' | 'a'..='z' => BidiClass::LeftToRight,
        '\0'..='\u{8}' | '\u{e}'..='\u{1b}' | '\u{7f}' => BidiClass::BoundaryNeutral,
        _ => BidiClass::OtherNeutral,
    }
}

/// The direction a page reads in: right to left when strong right-to-left letters outnumber left-to-right ones.
pub fn base_of<'a>(texts: impl IntoIterator<Item = &'a str>) -> Base {
    let (mut rtl, mut ltr) = (0usize, 0usize);
    for c in texts.into_iter().flat_map(str::chars) {
        match class_of(c) {
            BidiClass::RightToLeft | BidiClass::ArabicLetter => rtl += 1,
            BidiClass::LeftToRight => ltr += 1,
            _ => {}
        }
    }
    if rtl > ltr {
        Base::RightToLeft
    } else {
        Base::LeftToRight
    }
}

/// Reads `line`, whose characters are in left-to-right visual order, back into logical order.
pub fn visual_to_logical(line: &str, base: Base) -> String {
    if line.is_ascii() {
        return line.to_string();
    }
    if !line.chars().any(|c| {
        matches!(
            class_of(c),
            BidiClass::RightToLeft | BidiClass::ArabicLetter
        )
    }) {
        return line.to_string();
    }
    let mut chars: Vec<char> = line.chars().collect();
    let classes: Vec<BidiClass> = chars.iter().copied().map(class_of).collect();
    let levels = resolve_levels(&classes, base);
    for (c, &level) in chars.iter_mut().zip(&levels) {
        if level == 1 {
            *c = mirrored(*c);
        }
    }
    let mut order: Vec<usize> = (0..chars.len()).collect();
    let highest = levels.iter().copied().max().unwrap_or(0);
    for level in 1..=highest {
        reverse_runs_at_or_above(&mut order, &levels, level);
    }
    order.into_iter().map(|i| chars[i]).collect()
}

fn mirrored(c: char) -> char {
    MIRRORED
        .binary_search_by_key(&c, |&(from, _)| from)
        .map_or(c, |i| MIRRORED[i].1)
}

fn reverse_runs_at_or_above(order: &mut [usize], levels: &[u8], level: u8) {
    let mut start = 0;
    while start < order.len() {
        if levels[order[start]] < level {
            start += 1;
            continue;
        }
        let end = order[start..]
            .iter()
            .position(|&i| levels[i] < level)
            .map_or(order.len(), |len| start + len);
        order[start..end].reverse();
        start = end;
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Direction {
    Left,
    Right,
}

fn resolve_levels(classes: &[BidiClass], base: Base) -> Vec<u8> {
    let mut resolved = classes.to_vec();
    adopt_marked_neighbour(&mut resolved, base);
    resolve_separators(&mut resolved);
    let base_direction = match base {
        Base::LeftToRight => Direction::Left,
        Base::RightToLeft => Direction::Right,
    };
    let neutral_directions = resolve_neutrals(&resolved, base_direction);
    let strong_right_nearby = |i: usize| nearest_strong(&resolved, i) == Some(Direction::Right);
    resolved
        .iter()
        .enumerate()
        .map(|(i, class)| match class {
            BidiClass::LeftToRight => left_level(base_direction),
            BidiClass::RightToLeft | BidiClass::ArabicLetter => 1,
            BidiClass::ArabicNumber => 2,
            BidiClass::EuropeanNumber
                if base_direction == Direction::Right || strong_right_nearby(i) =>
            {
                2
            }
            BidiClass::EuropeanNumber => 0,
            _ => match neutral_directions[i] {
                Direction::Right => 1,
                Direction::Left => left_level(base_direction),
            },
        })
        .collect()
}

fn left_level(base: Direction) -> u8 {
    if base == Direction::Right { 2 } else { 0 }
}

fn is_nonspacing(class: BidiClass) -> bool {
    class == BidiClass::NonspacingMark
}

/// Marks follow the class of the character they sit on, which is the next one in visual order for right-to-left text.
fn adopt_marked_neighbour(classes: &mut [BidiClass], base: Base) {
    let original = classes.to_vec();
    for i in 0..classes.len() {
        if !is_nonspacing(original[i]) {
            continue;
        }
        let before = original[..i].iter().rev().find(|&&c| !is_nonspacing(c));
        let after = original[i + 1..].iter().find(|&&c| !is_nonspacing(c));
        let neighbour = match base {
            Base::RightToLeft => after.or(before),
            Base::LeftToRight => before.or(after),
        };
        classes[i] = neighbour.copied().unwrap_or(BidiClass::OtherNeutral);
    }
}

/// Rules W4 to W6: a separator between two numbers, and terminators beside a number, join the number.
fn resolve_separators(classes: &mut [BidiClass]) {
    use BidiClass::*;
    let original = classes.to_vec();
    for i in 1..classes.len().saturating_sub(1) {
        let (before, after) = (original[i - 1], original[i + 1]);
        match original[i] {
            CommonSeparator
                if before == after && matches!(before, EuropeanNumber | ArabicNumber) =>
            {
                classes[i] = before;
            }
            EuropeanSeparator if before == EuropeanNumber && after == EuropeanNumber => {
                classes[i] = EuropeanNumber;
            }
            _ => {}
        }
    }
    let mut i = 0;
    while i < classes.len() {
        if classes[i] != EuropeanTerminator {
            i += 1;
            continue;
        }
        let end = classes[i..]
            .iter()
            .position(|&c| c != EuropeanTerminator)
            .map_or(classes.len(), |len| i + len);
        let touches_number = (i > 0 && classes[i - 1] == EuropeanNumber)
            || classes.get(end) == Some(&EuropeanNumber);
        classes[i..end].fill(if touches_number {
            EuropeanNumber
        } else {
            OtherNeutral
        });
        i = end;
    }
    for class in classes.iter_mut() {
        if matches!(*class, EuropeanSeparator | CommonSeparator) {
            *class = OtherNeutral;
        }
    }
}

fn strong_direction(class: BidiClass) -> Option<Direction> {
    use BidiClass::*;
    match class {
        LeftToRight => Some(Direction::Left),
        RightToLeft | ArabicLetter | EuropeanNumber | ArabicNumber => Some(Direction::Right),
        _ => None,
    }
}

fn nearest_strong(classes: &[BidiClass], index: usize) -> Option<Direction> {
    let is_letter = |c: &BidiClass| {
        matches!(
            c,
            BidiClass::LeftToRight | BidiClass::RightToLeft | BidiClass::ArabicLetter
        )
    };
    let after = classes[index + 1..].iter().find(|c| is_letter(c));
    let before = classes[..index].iter().rev().find(|c| is_letter(c));
    after.or(before).copied().and_then(strong_direction)
}

/// Rules N1 and N2: neutrals between two runs of the same direction take it, otherwise the base direction.
fn resolve_neutrals(classes: &[BidiClass], base: Direction) -> Vec<Direction> {
    let mut out = vec![base; classes.len()];
    let mut i = 0;
    while i < classes.len() {
        if let Some(direction) = strong_direction(classes[i]) {
            out[i] = direction;
            i += 1;
            continue;
        }
        let end = classes[i..]
            .iter()
            .position(|&c| strong_direction(c).is_some())
            .map_or(classes.len(), |len| i + len);
        let before = i.checked_sub(1).and_then(|p| strong_direction(classes[p]));
        let after = classes.get(end).copied().and_then(strong_direction);
        let direction = match (before, after) {
            (Some(a), Some(b)) if a == b => a,
            _ => base,
        };
        out[i..end].fill(direction);
        i = end;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const SHALOM_LOGICAL: &str = "\u{5e9}\u{5dc}\u{5d5}\u{5dd}";
    const SHALOM_VISUAL: &str = "\u{5dd}\u{5d5}\u{5dc}\u{5e9}";

    #[test]
    fn text_without_right_to_left_letters_is_untouched() {
        let line = "Apple (2019), version 1.2: ready";
        assert_eq!(visual_to_logical(line, Base::LeftToRight), line);
        assert_eq!(visual_to_logical(line, Base::RightToLeft), line);
    }

    #[test]
    fn a_hebrew_word_is_reversed_back_to_logical_order() {
        assert_eq!(
            visual_to_logical(SHALOM_VISUAL, Base::RightToLeft),
            SHALOM_LOGICAL
        );
        assert_eq!(
            visual_to_logical(SHALOM_VISUAL, Base::LeftToRight),
            SHALOM_LOGICAL
        );
    }

    #[test]
    fn a_right_to_left_run_inside_left_to_right_text_is_reversed_alone() {
        let visual = format!("abc {SHALOM_VISUAL} def");
        let logical = format!("abc {SHALOM_LOGICAL} def");
        assert_eq!(visual_to_logical(&visual, Base::LeftToRight), logical);
    }

    #[test]
    fn a_right_to_left_line_with_latin_words_reads_the_whole_line_backwards() {
        let visual = format!("APPLE INC.\u{200e} {SHALOM_VISUAL}");
        let logical = format!("{SHALOM_LOGICAL} APPLE INC.\u{200e}");
        assert_eq!(visual_to_logical(&visual, Base::RightToLeft), logical);
    }

    #[test]
    fn digits_keep_their_order_inside_right_to_left_text() {
        let visual = format!("123 {SHALOM_VISUAL}");
        let logical = format!("{SHALOM_LOGICAL} 123");
        assert_eq!(visual_to_logical(&visual, Base::RightToLeft), logical);
        let visual = format!("{SHALOM_VISUAL} 2019/12/01 {SHALOM_VISUAL}");
        let logical = format!("{SHALOM_LOGICAL} 2019/12/01 {SHALOM_LOGICAL}");
        assert_eq!(visual_to_logical(&visual, Base::RightToLeft), logical);
    }

    #[test]
    fn arabic_indic_digits_keep_their_order() {
        let visual = "\u{661}\u{662}\u{663} \u{627}\u{628}";
        assert_eq!(
            visual_to_logical(visual, Base::RightToLeft),
            "\u{628}\u{627} \u{661}\u{662}\u{663}"
        );
    }

    #[test]
    fn brackets_around_a_right_to_left_run_are_mirrored_back() {
        let visual = format!("({SHALOM_VISUAL})");
        let logical = format!("({SHALOM_LOGICAL})");
        assert_eq!(visual_to_logical(&visual, Base::RightToLeft), logical);
    }

    #[test]
    fn punctuation_between_right_to_left_words_stays_between_them() {
        let visual = format!("{SHALOM_VISUAL} ,{SHALOM_VISUAL}");
        let logical = format!("{SHALOM_LOGICAL}, {SHALOM_LOGICAL}");
        assert_eq!(visual_to_logical(&visual, Base::RightToLeft), logical);
    }

    #[test]
    fn two_right_to_left_words_swap_places() {
        let a = "\u{5d0}\u{5d1}";
        let b = "\u{5d2}\u{5d3}";
        let visual = format!("{} {}", rev(b), rev(a));
        assert_eq!(
            visual_to_logical(&visual, Base::RightToLeft),
            format!("{a} {b}")
        );
    }

    #[test]
    fn page_direction_follows_the_stronger_script() {
        assert_eq!(base_of([SHALOM_VISUAL, "ab"]), Base::RightToLeft);
        assert_eq!(base_of([SHALOM_VISUAL, "abcde"]), Base::LeftToRight);
        assert_eq!(base_of(["123 !?"]), Base::LeftToRight);
    }

    #[test]
    fn classes_follow_the_unicode_data() {
        assert_eq!(class_of('a'), BidiClass::LeftToRight);
        assert_eq!(class_of('\u{5d0}'), BidiClass::RightToLeft);
        assert_eq!(class_of('\u{627}'), BidiClass::ArabicLetter);
        assert_eq!(class_of('\u{fe8e}'), BidiClass::ArabicLetter);
        assert_eq!(class_of('\u{661}'), BidiClass::ArabicNumber);
        assert_eq!(class_of('\u{591}'), BidiClass::NonspacingMark);
        assert_eq!(class_of('\u{5ff}'), BidiClass::RightToLeft);
    }

    fn rev(s: &str) -> String {
        s.chars().rev().collect()
    }
}
