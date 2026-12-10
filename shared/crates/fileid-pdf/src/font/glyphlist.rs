//! Glyph name to Unicode: the Adobe Glyph List plus the `uniXXXX` and `uXXXX` forms.

use super::agl_table::{NAME_END, NAMES, TEXT, TEXT_END};

/// Maps a glyph name to its text. Ligature names such as `f_i` and suffixed names such as `a.sc` resolve too.
pub fn lookup(name: &str) -> Option<String> {
    let base = name.split('.').next().filter(|b| !b.is_empty())?;
    let mut out = String::new();
    for part in base.split('_') {
        out.push_str(&component(part)?);
    }
    Some(out)
}

fn entry(joined: &'static str, ends: &[u16], i: usize) -> &'static str {
    let start = if i == 0 { 0 } else { usize::from(ends[i - 1]) };
    &joined[start..usize::from(ends[i])]
}

fn agl(name: &str) -> Option<&'static str> {
    let (mut lo, mut hi) = (0, NAME_END.len());
    while lo < hi {
        let mid = lo + (hi - lo) / 2;
        match entry(NAMES, &NAME_END, mid).cmp(name) {
            std::cmp::Ordering::Less => lo = mid + 1,
            std::cmp::Ordering::Greater => hi = mid,
            std::cmp::Ordering::Equal => return Some(entry(TEXT, &TEXT_END, mid)),
        }
    }
    None
}

fn component(part: &str) -> Option<String> {
    if let Some(text) = agl(part) {
        return Some(text.to_string());
    }
    if let Some(hex) = part
        .strip_prefix("uni")
        .filter(|h| h.len() >= 4 && h.len() % 4 == 0)
    {
        let units = (0..hex.len() / 4).map(|i| {
            u32::from_str_radix(&hex[i * 4..i * 4 + 4], 16)
                .ok()
                .and_then(char::from_u32)
        });
        return units.collect::<Option<String>>();
    }
    let hex = part
        .strip_prefix('u')
        .filter(|h| (4..=6).contains(&h.len()))?;
    u32::from_str_radix(hex, 16)
        .ok()
        .and_then(char::from_u32)
        .map(String::from)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn basic_and_latin1_names() {
        assert_eq!(lookup("A").as_deref(), Some("A"));
        assert_eq!(lookup("space").as_deref(), Some(" "));
        assert_eq!(lookup("eacute").as_deref(), Some("é"));
        assert_eq!(lookup("ydieresis").as_deref(), Some("ÿ"));
        assert_eq!(lookup("germandbls").as_deref(), Some("ß"));
    }

    #[test]
    fn unicode_forms_and_ligatures() {
        assert_eq!(lookup("uni20AC").as_deref(), Some("€"));
        assert_eq!(lookup("u1F600").as_deref(), Some("\u{1F600}"));
        assert_eq!(lookup("f_i").as_deref(), Some("f\u{0069}"));
        assert_eq!(lookup("a.sc").as_deref(), Some("a"));
        assert_eq!(lookup("fi").as_deref(), Some("\u{FB01}"));
    }

    #[test]
    fn every_packed_name_is_found_with_its_text() {
        assert_eq!(NAME_END.len(), TEXT_END.len());
        for i in 0..NAME_END.len() {
            let name = entry(NAMES, &NAME_END, i);
            assert!(i == 0 || entry(NAMES, &NAME_END, i - 1) < name);
            assert!(!entry(TEXT, &TEXT_END, i).is_empty());
            assert_eq!(agl(name), Some(entry(TEXT, &TEXT_END, i)));
        }
        assert_eq!(NAME_END.len(), 4281);
        assert_eq!(agl("dalethatafpatah"), Some("\u{5D3}\u{5B2}"));
    }

    #[test]
    fn unknown_names_are_none() {
        assert_eq!(lookup("g123"), None);
        assert_eq!(lookup(""), None);
        assert_eq!(lookup(".notdef"), None);
    }

    #[test]
    fn name_arrays_line_up_with_their_code_points() {
        assert_eq!(lookup("asciitilde").as_deref(), Some("~"));
        assert_eq!(lookup("ydieresis").as_deref(), Some("\u{FF}"));
        assert_eq!(lookup("sterling").as_deref(), Some("£"));
        assert_eq!(lookup("Thorn").as_deref(), Some("Þ"));
    }
}
