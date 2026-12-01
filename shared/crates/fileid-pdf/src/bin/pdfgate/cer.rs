//! Character error rate between two texts.

const MAX_CHARS: usize = 6000;

fn is_bidi_control(c: char) -> bool {
    matches!(c, '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
}

/// Whitespace is collapsed to single spaces; invisible direction marks, which poppler adds around runs, are dropped.
pub fn collapse_whitespace(text: &str) -> String {
    let visible: String = text.chars().filter(|&c| !is_bidi_control(c)).collect();
    visible.split_whitespace().collect::<Vec<_>>().join(" ")
}

pub fn strip_whitespace(text: &str) -> String {
    text.chars()
        .filter(|c| !c.is_whitespace() && !is_bidi_control(*c))
        .collect()
}

fn levenshtein(a: &[char], b: &[char]) -> usize {
    let mut previous: Vec<usize> = (0..=b.len()).collect();
    let mut current = vec![0; b.len() + 1];
    for (i, &ca) in a.iter().enumerate() {
        current[0] = i + 1;
        for (j, &cb) in b.iter().enumerate() {
            let substitution = previous[j] + usize::from(ca != cb);
            current[j + 1] = substitution.min(previous[j + 1] + 1).min(current[j] + 1);
        }
        std::mem::swap(&mut previous, &mut current);
    }
    previous[b.len()]
}

/// Edit distance over the first `MAX_CHARS` characters, divided by the reference length.
pub fn rate(reference: &str, candidate: &str) -> f64 {
    let reference: Vec<char> = reference.chars().take(MAX_CHARS).collect();
    let candidate: Vec<char> = candidate.chars().take(MAX_CHARS).collect();
    if reference.is_empty() {
        return if candidate.is_empty() { 0.0 } else { 1.0 };
    }
    levenshtein(&reference, &candidate) as f64 / reference.len() as f64
}

pub fn percentile(sorted: &[f64], p: f64) -> f64 {
    if sorted.is_empty() {
        return 0.0;
    }
    let index = ((sorted.len() - 1) as f64 * p).round() as usize;
    sorted[index.min(sorted.len() - 1)]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn identical_texts_have_zero_error() {
        assert_eq!(rate("hello world", "hello world"), 0.0);
    }

    #[test]
    fn one_substitution_in_ten_is_ten_percent() {
        assert!((rate("abcdefghij", "abcdefghiX") - 0.1).abs() < 1e-9);
    }

    #[test]
    fn empty_reference_cases() {
        assert_eq!(rate("", ""), 0.0);
        assert_eq!(rate("", "x"), 1.0);
        assert_eq!(rate("abc", ""), 1.0);
    }

    #[test]
    fn whitespace_helpers() {
        assert_eq!(collapse_whitespace("  a \n\t b  "), "a b");
        assert_eq!(strip_whitespace(" a b\n"), "ab");
    }

    #[test]
    fn percentiles_pick_ranked_values() {
        let v = [0.0, 0.1, 0.2, 0.3, 1.0];
        assert_eq!(percentile(&v, 0.5), 0.2);
        assert_eq!(percentile(&v, 0.95), 1.0);
        assert_eq!(percentile(&[], 0.5), 0.0);
    }
}
