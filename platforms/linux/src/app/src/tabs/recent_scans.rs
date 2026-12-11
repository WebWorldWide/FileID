// Settings ▸ Recent scans wording from the engine's per-session counts JSON
// (`scan_sessions.skipped`), matching the macOS rows. Pure, so it is tested headless.

use std::collections::BTreeMap;

use fileid_engine::util::display::{count_label, count_noun};

const REASONS: [(&str, &str, &str); 6] = [
    ("empty", "empty file", "empty files"),
    ("hidden", "hidden file", "hidden files"),
    ("system", "system or tool file", "system or tool files"),
    (
        "unsupported",
        "file of a kind FileID does not read",
        "files of a kind FileID does not read",
    ),
    (
        "cloudOnly",
        "file not downloaded from the cloud",
        "files not downloaded from the cloud",
    ),
    (
        "folders",
        "hidden, system or tool folder",
        "hidden, system or tool folders",
    ),
];

fn decoded_counts(json: Option<&str>) -> Option<BTreeMap<String, i64>> {
    fileid_json::from_str(json?).ok()
}

/// The row's file count, read as "files read" when the scan also says how many it saw.
pub fn files_text(total: i64, json: Option<&str>) -> String {
    let read = if seen_text(json).is_some() {
        " read"
    } else {
        ""
    };
    format!("{}{read}", count_noun(total, "file", "files"))
}

/// "Saw 130,108 files; 130,100 are in the library"; `None` for a scan recorded before the engine counted them.
pub fn seen_text(json: Option<&str>) -> Option<String> {
    let counts = decoded_counts(json)?;
    let seen = *counts.get("seen").filter(|seen| **seen > 0)?;
    let in_library = counts.get("catalogued").copied().unwrap_or(0);
    Some(format!(
        "Saw {}; {} {} in the library",
        count_noun(seen, "file", "files"),
        count_label(in_library),
        if in_library == 1 { "is" } else { "are" }
    ))
}

/// "Left out: 24 empty files, 2 hidden files, 3 folders"; `None` when nothing was left out.
pub fn skipped_text(json: Option<&str>) -> Option<String> {
    let counts = decoded_counts(json)?;
    let parts: Vec<String> = REASONS
        .iter()
        .filter_map(|(key, one, many)| {
            let count = *counts.get(*key).filter(|count| **count > 0)?;
            Some(count_noun(count, one, many))
        })
        .collect();
    (!parts.is_empty()).then(|| format!("Left out: {}", parts.join(", ")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_reason_is_named_with_its_count_empty_files_first() {
        let text = skipped_text(Some(
            r#"{"hidden":2,"empty":24,"unsupported":1,"cloudOnly":3,"folders":4}"#,
        ));
        assert_eq!(
            text.as_deref(),
            Some(
                "Left out: 24 empty files, 2 hidden files, 1 file of a kind FileID does not read, 3 files not downloaded from the cloud, 4 hidden, system or tool folders"
            )
        );
    }

    #[test]
    fn the_files_seen_and_the_files_in_the_library_are_stated() {
        assert_eq!(
            seen_text(Some(r#"{"seen":130108,"catalogued":130100,"empty":8}"#)).as_deref(),
            Some("Saw 130,108 files; 130,100 are in the library")
        );
        assert_eq!(
            seen_text(Some(r#"{"seen":1,"catalogued":1}"#)).as_deref(),
            Some("Saw 1 file; 1 is in the library")
        );
        assert_eq!(seen_text(Some(r#"{"empty":3}"#)), None);
        assert_eq!(seen_text(None), None);
        assert_eq!(
            files_text(130108, Some(r#"{"seen":130108,"catalogued":130100}"#)),
            "130,108 files read"
        );
        assert_eq!(files_text(12, None), "12 files");
    }

    #[test]
    fn a_scan_that_left_nothing_out_shows_no_line() {
        assert_eq!(skipped_text(None), None);
        assert_eq!(skipped_text(Some("{}")), None);
        assert_eq!(skipped_text(Some("not json")), None);
    }
}
