//! Final Restructure stage: keep what the user already organized.
//! See shared/docs/RESTRUCTURE.md. Files in named folders stay; no move crosses events or lands in
//! another format's folder; folder names never come from camera filenames or
//! tag identifiers; misfiled RAW/JPEG/video files move to their sibling format
//! folder; loose files captured during an event join it.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use super::discovery::FileKind;
use super::restructure::{Confidence, FileForClassify, ProposedMove};
use crate::util::civil_time;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FormatRole {
    Raw,
    Jpeg,
    Video,
    Photo,
}

const RAW_EXTENSIONS: &[&str] = &[
    "arw", "cr2", "cr3", "crw", "nef", "nrw", "dng", "raf", "orf", "rw2", "pef", "srw", "x3f", "3fr", "iiq",
    "rwl", "erf", "mef", "mos", "srf", "sr2",
];
const JPEG_EXTENSIONS: &[&str] = &["jpg", "jpeg", "jpe", "heic", "heif", "png", "tif", "tiff", "webp"];
const GENERIC_FOLDERS: &[&str] = &[
    "downloads", "downloaded", "new folder", "untitled folder", "untitled", "temp", "tmp", "misc",
    "miscellaneous", "other", "others", "stuff", "things", "files", "unsorted", "desktop", "dump", "inbox",
    "to sort", "to-sort", "import", "imports", "camera uploads", "dcim", "export", "exports", "screenshots",
    "screen shots", "lib", "photo library", "camera roll",
];

pub fn kill_switch_off() -> bool {
    std::env::var("FILEID_RESTRUCTURE_RESPECT").map(|v| v == "0").unwrap_or(false)
}

pub fn is_generic_folder_name(raw: &str) -> bool {
    let name = raw.trim().to_lowercase();
    if name.is_empty() || GENERIC_FOLDERS.contains(&name.as_str()) {
        return true;
    }
    for prefix in ["new folder", "untitled folder", "untitled"] {
        if let Some(rest) = name.strip_prefix(prefix) {
            if rest.is_empty() {
                return true;
            }
            if let Some(number) = rest.strip_prefix(' ')
                && !number.is_empty() && number.bytes().all(|b| b.is_ascii_digit()) {
                    return true;
                }
        }
    }
    let bytes = name.as_bytes();
    bytes.len() >= 6
        && bytes.len() <= 8
        && bytes[..3].iter().all(u8::is_ascii_digit)
        && bytes[3..].iter().all(|b| b.is_ascii_lowercase() || *b == b'_')
}

fn tokens(raw: &str) -> HashSet<String> {
    raw.to_lowercase()
        .split(|c: char| !c.is_alphabetic())
        .filter(|t| !t.is_empty())
        .map(str::to_string)
        .collect()
}

pub fn folder_role(raw: &str) -> Option<FormatRole> {
    let t = tokens(raw);
    let any = |words: &[&str]| words.iter().any(|w| t.contains(*w));
    if any(&["raw", "raws"]) {
        Some(FormatRole::Raw)
    } else if any(&["jpeg", "jpegs", "jpg", "jpgs"]) {
        Some(FormatRole::Jpeg)
    } else if any(&["video", "videos", "movies", "clips", "footage"]) {
        Some(FormatRole::Video)
    } else if any(&["photo", "photos", "pictures", "images", "stills"]) {
        Some(FormatRole::Photo)
    } else {
        None
    }
}

pub fn file_role(path: &Path, kind: FileKind) -> FormatRole {
    let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("");
    if RAW_EXTENSIONS.iter().any(|r| ext.eq_ignore_ascii_case(r)) {
        FormatRole::Raw
    } else if kind == FileKind::Video {
        FormatRole::Video
    } else if JPEG_EXTENSIONS.iter().any(|j| ext.eq_ignore_ascii_case(j)) {
        FormatRole::Jpeg
    } else {
        FormatRole::Photo
    }
}

pub fn fits(file: FormatRole, folder: Option<FormatRole>) -> bool {
    match folder {
        None => true,
        Some(FormatRole::Raw) => file == FormatRole::Raw,
        Some(FormatRole::Jpeg) => file == FormatRole::Jpeg,
        Some(FormatRole::Video) => file == FormatRole::Video,
        Some(FormatRole::Photo) => file != FormatRole::Video,
    }
}

fn folder_components<'a>(
    path: &'a Path,
    root: &Path,
) -> impl DoubleEndedIterator<Item = std::borrow::Cow<'a, str>> + Clone {
    path.strip_prefix(root)
        .ok()
        .and_then(Path::parent)
        .into_iter()
        .flat_map(|rel| rel.components())
        .map(|c| c.as_os_str().to_string_lossy())
}

pub fn components(path: &Path, root: &Path) -> Vec<String> {
    folder_components(path, root).map(std::borrow::Cow::into_owned).collect()
}

pub fn is_organized(path: &Path, root: &Path) -> bool {
    folder_components(path, root).any(|f| !is_generic_folder_name(&f))
}

pub fn event_root(path: &Path, root: &Path) -> Option<String> {
    folder_components(path, root).next().map(std::borrow::Cow::into_owned)
}

pub fn is_usable_folder_name(name: &str) -> bool {
    let trimmed = name.trim();
    if trimmed.contains('_') {
        return false;
    }
    if trimmed.is_ascii() {
        if trimmed.len() < 3 {
            return false;
        }
        if trimmed.len() <= 128 {
            let mut buf = ['\0'; 128];
            for (slot, b) in buf.iter_mut().zip(trimmed.bytes()) {
                *slot = b.to_ascii_lowercase() as char;
            }
            let lower = &buf[..trimmed.len()];
            return !has_camera_stem(lower) && !has_short_prefixed_number(lower);
        }
    } else if trimmed.chars().count() < 3 {
        return false;
    }
    let lower: Vec<char> = trimmed.to_lowercase().chars().collect();
    !has_camera_stem(&lower) && !has_short_prefixed_number(&lower)
}

fn is_word_char(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

fn ascii_digits(chars: &[char]) -> usize {
    chars.iter().take_while(|c| c.is_ascii_digit()).count()
}

/// `\b(dsc|dscf|dscn|img|imgp|pxl|mvi|gopr|gp|dji|p\d{3}|_mg|mg)[_-]?\d{3,}`
fn has_camera_stem(lower: &[char]) -> bool {
    const PREFIXES: &[&str] = &["dsc", "dscf", "dscn", "img", "imgp", "pxl", "mvi", "gopr", "gp", "dji", "_mg", "mg"];
    let digits_follow = |at: usize| {
        let separated = matches!(lower.get(at), Some('_' | '-')) && ascii_digits(&lower[at + 1..]) >= 3;
        separated || ascii_digits(&lower[at.min(lower.len())..]) >= 3
    };
    (0..lower.len()).filter(|&i| is_word_char(lower[i]) && (i == 0 || !is_word_char(lower[i - 1]))).any(|i| {
        let rest = &lower[i..];
        let named = PREFIXES.iter().any(|prefix| {
            let len = prefix.chars().count();
            rest.len() >= len && rest.iter().take(len).copied().eq(prefix.chars()) && digits_follow(i + len)
        });
        named || (rest.first() == Some(&'p') && ascii_digits(&rest[1..]) >= 3 && digits_follow(i + 4))
    })
}

/// `\b[a-z]{0,4}\d{4,}\b`
fn has_short_prefixed_number(lower: &[char]) -> bool {
    lower.split(|c| !is_word_char(*c)).any(|word| {
        let letters = word.iter().take_while(|c| c.is_ascii_lowercase()).count();
        let digits = ascii_digits(&word[letters..]);
        letters <= 4 && digits >= 4 && letters + digits == word.len()
    })
}

fn is_month_or_year(folder: &str) -> bool {
    (folder.len() == 4 && folder.chars().all(|c| c.is_ascii_digit()))
        || [
            "January", "February", "March", "April", "May", "June", "July", "August", "September", "October",
            "November", "December",
        ]
        .contains(&folder)
}

pub fn keep(m: &ProposedMove, kind: FileKind, root: &Path) -> bool {
    if is_organized(&m.source, root) {
        return is_format_correction(m, kind, root);
    }
    let role = file_role(&m.source, kind);
    let mut dest = folder_components(&m.destination, root);
    if let Some(last) = dest.next_back()
        && !fits(role, folder_role(&last))
    {
        return false;
    }
    folder_components(&m.destination, root).all(|folder| {
        folder_components(&m.source, root).any(|existing| existing == folder)
            || is_usable_folder_name(&folder)
            || folder_role(&folder).is_some()
            || is_month_or_year(&folder)
    })
}

pub fn is_format_correction(m: &ProposedMove, kind: FileKind, root: &Path) -> bool {
    let mut from = folder_components(&m.source, root);
    let mut to = folder_components(&m.destination, root);
    let (Some(from_last), Some(to_last)) = (from.next_back(), to.next_back()) else {
        return false;
    };
    if !from.clone().eq(to) || from.next().is_none() {
        return false;
    }
    let role = file_role(&m.source, kind);
    let (source, destination) = (folder_role(&from_last), folder_role(&to_last));
    destination.is_some() && !fits(role, source) && fits(role, destination)
}

pub fn format_corrections(files: &[FileForClassify], root: &Path) -> Vec<ProposedMove> {
    let mut siblings: HashMap<PathBuf, Vec<(String, FormatRole)>> = HashMap::new();
    for f in files {
        let Some(folder) = f.source.parent() else { continue };
        let Some(parent) = folder.parent() else { continue };
        let name = folder.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        if let Some(role) = folder_role(&name).filter(|r| *r != FormatRole::Photo) {
            let list = siblings.entry(parent.to_path_buf()).or_default();
            if !list.iter().any(|(n, _)| *n == name) {
                list.push((name, role));
            }
        }
    }
    for list in siblings.values_mut() {
        crate::util::sort::sort_by(list, |a, b| a.0.cmp(&b.0));
    }
    let mut out = Vec::new();
    for f in files.iter().filter(|f| is_organized(&f.source, root)) {
        let (Some(folder), Some(name)) = (f.source.parent(), f.source.file_name()) else { continue };
        let Some(parent) = folder.parent() else { continue };
        let folder_name = folder.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let role = file_role(&f.source, f.kind);
        let Some(current) = folder_role(&folder_name).filter(|r| *r != FormatRole::Photo) else { continue };
        if fits(role, Some(current)) {
            continue;
        }
        let Some((target, _)) = siblings.get(parent).and_then(|l| l.iter().find(|(_, r)| fits(role, Some(*r))))
        else {
            continue;
        };
        out.push(ProposedMove {
            file_id: f.file_id,
            source: f.source.clone(),
            destination: parent.join(target).join(name),
            category: target.clone(),
            confidence: Confidence::Auto,
            reason: Some(format!(
                "A {} file in a {} folder; moved to its sibling {target} folder.",
                role_label(role),
                role_label(current)
            )),
        });
    }
    out
}

fn role_label(role: FormatRole) -> &'static str {
    match role {
        FormatRole::Raw => "RAW",
        FormatRole::Video => "video",
        FormatRole::Jpeg | FormatRole::Photo => "JPEG",
    }
}

/// Loose photos and videos split into events wherever consecutive capture
/// times are more than `gap` seconds apart. Events of at least `min_files` get
/// a dated folder (`Photos/2026/2026-09-19`, or a range for multi-day events);
/// the rest go to `Photos/<year>/<Month>`. Day names use `zone` per photo (the
/// machine's local time zone in production, so daylight-saving time applies) so
/// an evening photo isn't filed under the next day.
pub fn loose_event_destinations(
    files: &[FileForClassify],
    root: &Path,
    gap: f64,
    min_files: usize,
    zone: &impl civil_time::Zone,
) -> HashMap<i64, (PathBuf, String)> {
    loose_event_destinations_iter(files.iter(), root, gap, min_files, zone)
}

fn loose_event_destinations_iter<'a>(
    files: impl Iterator<Item = &'a FileForClassify>,
    root: &Path,
    gap: f64,
    min_files: usize,
    zone: &impl civil_time::Zone,
) -> HashMap<i64, (PathBuf, String)> {
    let mut loose: Vec<(&FileForClassify, f64)> = files
        .filter(|f| matches!(f.kind, FileKind::Image | FileKind::Video) && !is_organized(&f.source, root))
        .map(|f| (f, f.date_unix()))
        .filter(|(_, t)| *t >= super::restructure::MIN_PLAUSIBLE_UNIX)
        .collect();
    crate::util::sort::sort_by(&mut loose, |a, b| a.1.total_cmp(&b.1).then_with(|| a.0.source.cmp(&b.0.source)));
    let mut out = HashMap::new();
    let local = |t: f64| civil_time::wall_time(zone, t as i64).map(civil_time::DateTime::date);
    let mut start_idx = 0usize;
    while start_idx < loose.len() {
        let mut end_idx = start_idx + 1;
        while end_idx < loose.len() && loose[end_idx].1 - loose[end_idx - 1].1 <= gap {
            end_idx += 1;
        }
        let group = &loose[start_idx..end_idx];
        start_idx = end_idx;
        let (Some(start), Some(end)) = (local(group[0].1), local(group[group.len() - 1].1)) else { continue };
        let (folder, reason) = if group.len() >= min_files {
            let same_day = start == end;
            let name = if same_day { start.to_string() } else { format!("{start} to {:02}-{:02}", end.month(), end.day()) };
            let spoken = |day: civil_time::Date| format!("{} {}, {}", day.short_month_name(), day.day(), day.padded_year());
            let when = if same_day { format!("on {}", spoken(start)) } else { format!("from {} to {}", spoken(start), spoken(end)) };
            (
                root.join("Photos").join(start.year().to_string()).join(name),
                format!("One of {} photos taken {when}; kept together as an event.", group.len()),
            )
        } else {
            (
                root.join("Photos").join(start.year().to_string()).join(start.month_name()),
                format!("Taken in {} {}.", start.month_name(), start.year()),
            )
        };
        for (file, _) in group {
            if let Some(name) = file.source.file_name() {
                out.insert(file.file_id, (folder.join(name), reason.clone()));
            }
        }
    }
    out
}

pub struct EventSpan {
    pub folder: PathBuf,
    pub start: f64,
    pub end: f64,
    pub format_folders: Vec<(PathBuf, FormatRole)>,
}

pub fn event_spans(files: &[FileForClassify], root: &Path) -> Vec<EventSpan> {
    let mut by_top: HashMap<String, (Vec<f64>, HashSet<PathBuf>)> = HashMap::new();
    for f in files {
        let mut folders = folder_components(&f.source, root);
        let Some(top) = folders.next() else { continue };
        if is_generic_folder_name(&top) {
            continue;
        }
        let t = f.date_unix();
        let format_parent = folders
            .next_back()
            .or_else(|| Some(top.clone()))
            .and_then(|n| folder_role(&n))
            .and_then(|_| f.source.parent());
        if t >= super::restructure::MIN_PLAUSIBLE_UNIX || format_parent.is_some() {
            let (times, formats) = if let Some(entry) = by_top.get_mut(top.as_ref()) {
                entry
            } else {
                by_top.entry(top.into_owned()).or_default()
            };
            if t >= super::restructure::MIN_PLAUSIBLE_UNIX {
                times.push(t);
            }
            if let Some(parent) = format_parent
                && !formats.contains(parent)
            {
                formats.insert(parent.to_path_buf());
            }
        }
    }
    let mut spans: Vec<EventSpan> = by_top
        .into_iter()
        .filter_map(|(top, (mut values, formats))| {
            if values.len() < 5 {
                return None;
            }
            crate::util::sort::sort_by(&mut values, f64::total_cmp);
            let lo = values[((values.len() - 1) as f64 * 0.1) as usize];
            let hi = values[((values.len() - 1) as f64 * 0.9) as usize];
            if hi - lo > 4.0 * 86_400.0 {
                return None;
            }
            let mut format_folders: Vec<(PathBuf, FormatRole)> = formats
                .into_iter()
                .filter_map(|p| {
                    let role = folder_role(&p.file_name()?.to_string_lossy())?;
                    Some((p, role))
                })
                .collect();
            crate::util::sort::sort_by(&mut format_folders, |a, b| a.0.cmp(&b.0));
            Some(EventSpan { folder: root.join(&top), start: lo, end: hi, format_folders })
        })
        .collect();
    crate::util::sort::sort_by(&mut spans, |a, b| a.start.total_cmp(&b.start));
    spans
}

pub fn event_destination(f: &FileForClassify, spans: &[EventSpan]) -> Option<PathBuf> {
    if !matches!(f.kind, FileKind::Image | FileKind::Video) {
        return None;
    }
    let t = f.date_unix();
    if t < super::restructure::MIN_PLAUSIBLE_UNIX {
        return None;
    }
    let slack = 3.0 * 3_600.0;
    let mut matched_span: Option<&EventSpan> = None;
    for s in spans {
        if t >= s.start - slack && t <= s.end + slack {
            if matched_span.is_some() {
                return None;
            }
            matched_span = Some(s);
        }
    }
    let span = matched_span?;
    let role = file_role(&f.source, f.kind);
    let mut exact_match: Option<&Path> = None;
    let mut exact_count = 0usize;
    let mut general_match: Option<&Path> = None;
    let mut general_count = 0usize;
    for (p, r) in &span.format_folders {
        if *r == role {
            exact_match = Some(p.as_path());
            exact_count += 1;
        }
        if *r == FormatRole::Photo && role != FormatRole::Video {
            general_match = Some(p.as_path());
            general_count += 1;
        }
    }
    let folder = match (exact_count, general_count) {
        (1, _) => exact_match.unwrap(),
        (_, 1) => general_match.unwrap(),
        _ => span.folder.as_path(),
    };
    Some(folder.join(f.source.file_name()?))
}

pub fn apply(proposed: Vec<ProposedMove>, files: &[FileForClassify], root: &Path) -> (Vec<ProposedMove>, HashSet<PathBuf>) {
    let kinds: HashMap<i64, usize> = files.iter().enumerate().map(|(i, f)| (f.file_id, i)).collect();
    let spans = event_spans(files, root);
    let mut kept: Vec<ProposedMove> = proposed
        .into_iter()
        .filter(|m| keep(m, kinds.get(&m.file_id).map(|&i| files[i].kind).unwrap_or(FileKind::Other), root))
        .collect();
    let mut index_by_id: HashMap<i64, usize> = kept.iter().enumerate().map(|(i, m)| (m.file_id, i)).collect();
    for fix in format_corrections(files, root) {
        if let std::collections::hash_map::Entry::Vacant(e) = index_by_id.entry(fix.file_id) {
            e.insert(kept.len());
            kept.push(fix);
        }
    }
    let loose = loose_event_destinations_iter(
        files.iter().filter(|f| event_destination(f, &spans).is_none()),
        root,
        8.0 * 3_600.0,
        5,
        &civil_time::Local,
    );
    let mut loose_entries: Vec<(i64, (PathBuf, String))> = loose.into_iter().collect();
    crate::util::sort::sort_by_key(&mut loose_entries, |(id, _)| kinds.get(id).map(|&i| &files[i].source));
    for (id, (target, reason)) in loose_entries {
        let Some(&file_idx) = kinds.get(&id) else { continue };
        let file = &files[file_idx];
        if file.source == target {
            continue;
        }
        let category = target
            .parent()
            .and_then(Path::file_name)
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        let proposal = ProposedMove {
            file_id: id,
            source: file.source.clone(),
            destination: target,
            category,
            confidence: Confidence::Auto,
            reason: Some(reason),
        };
        if let Some(&i) = index_by_id.get(&id) {
            kept[i] = proposal;
        } else {
            index_by_id.insert(id, kept.len());
            kept.push(proposal);
        }
    }
    for m in &mut kept {
        if is_organized(&m.source, root) {
            continue;
        }
        let Some(&file_idx) = kinds.get(&m.file_id) else { continue };
        let f = &files[file_idx];
        if let Some(destination) = event_destination(f, &spans) {
            let event = event_root(&destination, root).unwrap_or_default();
            m.category = destination
                .parent()
                .and_then(Path::file_name)
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default();
            m.destination = destination;
            m.confidence = Confidence::Auto;
            m.reason = Some(format!("Captured during {event}; filed with it."));
        }
    }
    let moving: HashSet<&Path> = kept.iter().filter_map(|m| m.source.parent()).collect();
    let mut untouched = HashSet::new();
    for f in files {
        if is_organized(&f.source, root)
            && let Some(parent) = f.source.parent()
            && !moving.contains(parent)
            && !untouched.contains(parent)
        {
            untouched.insert(parent.to_path_buf());
        }
    }
    (kept, untouched)
}

#[cfg(test)]
mod tests {
    use super::*;

    const ROOT: &str = "/Volumes/Adlon/Camera";

    fn file(id: i64, rel: &str, kind: FileKind, t: Option<f64>) -> FileForClassify {
        FileForClassify {
            file_id: id,
            source: Path::new(ROOT).join(rel),
            kind,
            modified_unix: t.unwrap_or(0.0),
            created_unix: t,
            person_name: None,
            location_lat: None,
            location_lon: None,
            has_text: false,
            vlm_proposed: None,
            identity: None,
        }
    }

    fn mv(id: i64, from: &str, to: &str) -> ProposedMove {
        ProposedMove {
            file_id: id,
            source: Path::new(ROOT).join(from),
            destination: Path::new(ROOT).join(to),
            category: "x".into(),
            confidence: Confidence::Auto,
            reason: None,
        }
    }

    #[test]
    fn generic_names_and_roles() {
        for n in ["Downloads", "DCIM", "100MSDCF", "New Folder 2", "untitled folder", "Misc"] {
            assert!(is_generic_folder_name(n), "{n}");
        }
        for n in ["Kyle Baseball Game 9-19-26", "Hunter", "Photos", "RAWs"] {
            assert!(!is_generic_folder_name(n), "{n}");
        }
        assert_eq!(folder_role("RAWs"), Some(FormatRole::Raw));
        assert_eq!(folder_role("Edited JPEGs"), Some(FormatRole::Jpeg));
        assert_eq!(folder_role("Videos"), Some(FormatRole::Video));
        assert_eq!(folder_role("Hunter"), None);
    }

    #[test]
    fn organized_files_stay_and_events_never_mix() {
        let root = Path::new(ROOT);
        assert!(!keep(&mv(1, "Kyle Baseball Game 9-19-26/Photos/RAWs/D1.ARW", "Kyle Baseball Game 9-20-26/Hunter/RAW/D1.ARW"), FileKind::Image, root));
        assert!(!keep(&mv(2, "Eckerts 10-4-26/Photos/JPEGs/D2.JPG", "SIUE Homecoming 9-26-26/Photos/Edited JPEGs/D2.JPG"), FileKind::Image, root));
    }

    #[test]
    fn loose_files_organized_but_not_into_wrong_formats_or_junk_names() {
        let root = Path::new(ROOT);
        assert!(keep(&mv(1, "IMG_1.JPG", "Photos/2026/September/IMG_1.JPG"), FileKind::Image, root));
        assert!(!keep(&mv(2, "Downloads/IMG_2.JPG", "Kyle Baseball Game 9-20-26/Hunter/RAW/IMG_2.JPG"), FileKind::Image, root));
        assert!(!keep(&mv(3, "IMG_3.JPG", "Dsc01548 Sunglasses/IMG_3.JPG"), FileKind::Image, root));
        assert!(!keep(&mv(4, "Downloads/C1.MP4", "Consumer_electronics Computer/C1.MP4"), FileKind::Video, root));
    }

    #[test]
    fn misfiled_formats_move_to_sibling() {
        let files = vec![
            file(1, "Eckerts 10-4-26/Photos/JPEGs/D9.ARW", FileKind::Image, None),
            file(2, "Eckerts 10-4-26/Photos/JPEGs/D9.JPG", FileKind::Image, None),
            file(3, "Eckerts 10-4-26/Photos/RAWs/D8.ARW", FileKind::Image, None),
        ];
        let fixes = format_corrections(&files, Path::new(ROOT));
        assert_eq!(fixes.len(), 1);
        assert_eq!(fixes[0].destination, Path::new(ROOT).join("Eckerts 10-4-26/Photos/RAWs/D9.ARW"));
        assert_eq!(
            fixes[0].reason.as_deref(),
            Some("A RAW file in a JPEG folder; moved to its sibling RAWs folder.")
        );
        assert!(keep(&fixes[0], FileKind::Image, Path::new(ROOT)));
    }

    #[test]
    fn loose_files_join_their_event() {
        let day = 1_790_000_000.0;
        let mut files: Vec<_> = (0..6)
            .map(|i| file(i, &format!("Kyle Baseball Game 9-19-26/Photos/RAWs/K{i}.ARW"), FileKind::Image, Some(day + i as f64 * 600.0)))
            .collect();
        files.extend((0..6).map(|i| file(20 + i, &format!("Eckerts 10-4-26/Photos/JPEGs/E{i}.JPG"), FileKind::Image, Some(day + 15.0 * 86_400.0 + i as f64 * 600.0))));
        let spans = event_spans(&files, Path::new(ROOT));
        assert_eq!(spans.len(), 2);
        let loose = file(99, "Downloads/D5.ARW", FileKind::Image, Some(day + 1_200.0));
        assert_eq!(event_destination(&loose, &spans), Some(Path::new(ROOT).join("Kyle Baseball Game 9-19-26/Photos/RAWs/D5.ARW")));
        let old = file(98, "Downloads/old.JPG", FileKind::Image, Some(day - 200.0 * 86_400.0));
        assert_eq!(event_destination(&old, &spans), None);
    }

    #[test]
    fn a_pdf_or_song_made_during_an_event_is_not_filed_into_the_photo_event() {
        let day = 1_790_000_000.0;
        let files: Vec<_> = (0..6)
            .map(|i| file(i, &format!("Kyle Baseball Game 9-19-26/Photos/RAWs/K{i}.ARW"), FileKind::Image, Some(day + i as f64 * 600.0)))
            .collect();
        let spans = event_spans(&files, Path::new(ROOT));
        for (name, kind) in [("Downloads/receipt.pdf", FileKind::Pdf), ("Downloads/song.m4a", FileKind::Audio), ("Downloads/notes.docx", FileKind::Doc)] {
            assert_eq!(event_destination(&file(90, name, kind, Some(day + 1_200.0)), &spans), None, "{name}");
        }
        let (moves, _) = apply(vec![mv(91, "Downloads/receipt.pdf", "Documents/receipt.pdf")], &[file(91, "Downloads/receipt.pdf", FileKind::Pdf, Some(day + 1_200.0))], Path::new(ROOT));
        assert!(moves.iter().all(|m| !m.destination.starts_with(Path::new(ROOT).join("Kyle Baseball Game 9-19-26"))));
    }

    #[test]
    fn loose_photos_group_into_dated_events() {
        let utc = civil_time::FixedOffset::UTC;
        let sep19 = 1_789_812_000.0;
        let oct4 = sep19 + 15.0 * 86_400.0;
        let mut files: Vec<_> = (0..6).map(|i| file(i, &format!("Downloads/A{i}.JPG"), FileKind::Image, Some(sep19 + i as f64 * 900.0))).collect();
        files.extend((0..5).map(|i| file(10 + i, &format!("B{i}.JPG"), FileKind::Image, Some(oct4 + i as f64 * 1_800.0))));
        files.push(file(20, "Downloads/lonely.JPG", FileKind::Image, Some(oct4 + 40.0 * 86_400.0)));
        files.push(file(21, "Kyle Baseball Game 9-19-26/Photos/JPEGs/K.JPG", FileKind::Image, Some(sep19)));
        let out = loose_event_destinations(&files, Path::new(ROOT), 8.0 * 3_600.0, 5, &utc);
        let root = Path::new(ROOT);
        assert_eq!(out[&0].0, root.join("Photos/2026/2026-09-19/A0.JPG"));
        assert_eq!(out[&14].0, root.join("Photos/2026/2026-10-04/B4.JPG"));
        assert_eq!(out[&20].0, root.join("Photos/2026/November/lonely.JPG"));
        assert!(!out.contains_key(&21));
        let trip: Vec<_> = (0..6).map(|i| file(30 + i, &format!("trip{i}.JPG"), FileKind::Image, Some(sep19 + i as f64 * 5.0 * 3_600.0))).collect();
        let out = loose_event_destinations(&trip, root, 8.0 * 3_600.0, 5, &utc);
        assert_eq!(out[&30].0, root.join("Photos/2026/2026-09-19 to 09-20/trip0.JPG"));
    }

    #[test]
    fn camera_names_and_tag_ids_are_not_folder_names() {
        for n in [
            "Dsc01548 Sunglasses",
            "Consumer_electronics Computer",
            "IMG 4821",
            "dsc01548abc",
            "IMG-4821",
            "DSCF0042 Lake",
            "p1000123",
            "GOPR0042",
            "Trip 2026",
            "abcd12345",
        ] {
            assert!(!is_usable_folder_name(n), "{n}");
        }
        for n in ["Dogs", "Lake Trip", "Top 100", "Room 101", "Highway 101", "Photo 365", "abc123", "Canon1234", "abcde1234"] {
            assert!(is_usable_folder_name(n), "{n}");
        }
    }

    #[test]
    fn generic_names_need_exact_numbered_form() {
        for n in ["New Folder", "new folder 3", "Untitled Folder 12", "untitled 2"] {
            assert!(is_generic_folder_name(n), "{n}");
        }
        for n in ["new folder3", "untitled  2", "untitled folder x", "New Folders"] {
            assert!(!is_generic_folder_name(n), "{n}");
        }
    }

    #[derive(Clone, Copy)]
    struct CentralTime;

    impl civil_time::Zone for CentralTime {
        fn utc_offset(&self, utc: i64) -> Option<i32> {
            let month = civil_time::DateTime::from_unix(utc)?.date().month();
            Some(if (4..=10).contains(&month) { -5 * 3_600 } else { -6 * 3_600 })
        }
    }

    #[test]
    fn loose_event_days_use_each_photos_own_offset() {
        let july20_0030_cdt = 1_784_525_400.0;
        let files: Vec<_> =
            (0..5).map(|i| file(i, &format!("S{i}.JPG"), FileKind::Image, Some(july20_0030_cdt + i as f64 * 300.0))).collect();
        let root = Path::new(ROOT);
        let summer = loose_event_destinations(&files, root, 8.0 * 3_600.0, 5, &CentralTime);
        assert_eq!(summer[&0].0, root.join("Photos/2026/2026-07-20/S0.JPG"));
        let winter_offset = civil_time::FixedOffset::west(6 * 3_600).unwrap();
        let fixed = loose_event_destinations(&files, root, 8.0 * 3_600.0, 5, &winter_offset);
        assert_eq!(fixed[&0].0, root.join("Photos/2026/2026-07-19/S0.JPG"));
    }
}
