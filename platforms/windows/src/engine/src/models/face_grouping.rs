//! Face grouping is opt-in. The face models (YuNet, SFace, Face Mesh) are not part of any default install: they download
//! only after the user has read and accepted the note below, and the user can remove them, with the face data they made,
//! at any time. The acceptance is recorded with the other model terms (`license.rs`).

use std::path::Path;

use super::license::{self, LicensePolicy};
use super::registry::{installation_complete, lookup_full, LookupResult};

/// The id of the face grouping entry in the model catalog.
pub const ITEM_ID: &str = "face_grouping";

/// The catalog actions an app sends to record the user's confirmation and to remove face grouping.
pub const ACCEPT_ACTION: &str = "acceptFaceGrouping";
pub const REMOVE_ACTION: &str = "removeFaceGrouping";

const POLICY_KEY: &str = "FaceGrouping";
const REVIEWED_AT: &str = "2026-12-02";
const TERMS_URL: &str = "https://huggingface.co/opencv/face_recognition_sface";

pub const TERMS_TEXT: &str = "Face grouping finds the same person across your photos. The face model it uses was trained by its authors on \
public research datasets whose terms do not clearly allow commercial use. FileID runs it only on this device, and \
nothing about your photos or faces leaves it. You can remove face grouping at any time in Settings, which also deletes \
the face data it made.";

/// What a full install downloads: the detector and embedder, then the landmark model for the closed-eye check.
pub const INSTALL_KINDS: [&str; 2] = ["arcface", "face_mesh"];

const FACE_KINDS: [&str; 9] = [
    "arcface",
    "arcface_default",
    "arcface_iresnet50",
    "arcface_mobileface",
    "arcface_scrfd",
    "yunet_sface",
    "sface",
    "face_mesh",
    ITEM_ID,
];

pub fn is_face_kind(kind: &str) -> bool {
    FACE_KINDS.contains(&kind)
}

pub fn policy() -> LicensePolicy {
    LicensePolicy {
        key: POLICY_KEY,
        display_name: "face grouping note",
        terms_url: TERMS_URL,
        reviewed_at: REVIEWED_AT,
        terms_text: Some(TERMS_TEXT),
    }
}

pub fn accepted(state_root: &Path) -> bool {
    license::is_accepted(state_root, &policy())
}

pub fn accept(state_root: &Path) -> crate::util::error::Result<()> {
    license::record(state_root, &policy())
}

/// Face grouping is installed when the face embedder is. The landmark model only serves the closed-eye check, so it
/// can be missing.
pub fn installed() -> bool {
    #[cfg(test)]
    if PRETEND_INSTALLED.load(std::sync::atomic::Ordering::Relaxed) {
        return true;
    }
    matches!(lookup_full("arcface"), LookupResult::Found(model) if installation_complete(&model))
}

pub fn download_bytes() -> u64 {
    INSTALL_KINDS
        .iter()
        .filter_map(|kind| match lookup_full(kind) {
            LookupResult::Found(model) => Some(model.files.iter().map(|file| file.approx_bytes).sum::<u64>()),
            LookupResult::Unknown => None,
        })
        .sum()
}

/// Deletes every face model file under the models folder, in both on-disk layouts, with the install records that vouch
/// for them. Returns how many files were deleted.
pub fn remove_models() -> crate::util::error::Result<usize> {
    let mut removed = 0;
    for kind in INSTALL_KINDS {
        let LookupResult::Found(model) = lookup_full(kind) else { continue };
        if let Some(sentinel) = super::registry::sentinel_path(&model) {
            let _ = std::fs::remove_file(sentinel);
        }
        for file in &model.files {
            for path in [file.dest.clone(), crate::paths::installed_model_file(&file.dest)] {
                if crate::paths::bundled_models_dir().is_some_and(|root| path.starts_with(root)) { continue; }
                match std::fs::remove_file(&path) {
                    Ok(()) => removed += 1,
                    Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
                    Err(error) => return Err(crate::util::error::Error::new(error).context(format!("deleting {}", path.display()))),
                }
                if let Some(folder) = path.parent()
                    && crate::paths::models_dir().is_ok_and(|root| folder != root)
                {
                    let _ = std::fs::remove_dir(folder);
                }
            }
        }
    }
    Ok(removed)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_face_kind_asks_for_the_note_and_no_other_kind_does() {
        for kind in FACE_KINDS {
            let policy = license::policy_for(kind).unwrap_or_else(|| panic!("{kind} has no policy"));
            assert_eq!(policy.key, "FaceGrouping");
            assert_eq!(policy.terms_text, Some(TERMS_TEXT));
        }
        for other in ["mobileclip_s2", "clip_text", "ram_plus", "bge_text", "qwen3_vl_4b"] {
            assert!(license::policy_for(other).is_none(), "{other}");
        }
    }

    #[test]
    fn the_note_says_what_the_owner_decided_in_plain_words() {
        for phrase in [
            "trained by its authors on public research datasets",
            "terms do not clearly allow commercial use",
            "only on this device",
            "remove face grouping at any time",
        ] {
            assert!(TERMS_TEXT.replace('\n', " ").contains(phrase), "{phrase}");
        }
        assert!(TERMS_TEXT.chars().count() <= 2000);
    }

    #[test]
    fn acceptance_is_recorded_with_the_other_model_terms() {
        let root = std::env::temp_dir().join(format!("fileid-face-grouping-{}", std::process::id()));
        assert!(!accepted(&root));
        accept(&root).unwrap();
        assert!(accepted(&root));
        let stored: Vec<String> = fileid_json::from_slice(&std::fs::read(license::store_path(&root)).unwrap()).unwrap();
        assert_eq!(stored, ["ModelLicenseAccepted:FaceGrouping:2026-12-02"]);
        std::fs::remove_dir_all(root).ok();
    }
}

/// The real weights are pinned by SHA-256 and cannot be faked, so tests that need an installed state set this.
#[cfg(test)]
pub(crate) static PRETEND_INSTALLED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Tests that read or change the recorded acceptance share one state folder; they take this lock.
#[cfg(test)]
pub(crate) static ACCEPTANCE_TESTS: crate::util::sync::Mutex<()> = crate::util::sync::Mutex::new(());
