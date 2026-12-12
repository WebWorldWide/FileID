//! Opt-in model license terms and the on-device record of acceptance: `<state root>/model-licenses.json`, a sorted JSON
//! array of `ModelLicenseAccepted:<policy>:<reviewedAt>` keys (the format WinUI writes, so every front end shares it).
//! A re-review bumps `reviewedAt` and so asks again. Policy URLs and dates come from `shared/models/manifest.json`
//! (`licensePolicies`).

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use crate::util::error::{Context as _, Result};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LicensePolicy {
    pub key: &'static str,
    pub display_name: &'static str,
    pub terms_url: &'static str,
    pub reviewed_at: &'static str,
    /// The plain-language note shown before install, when the policy has one instead of a linked licence.
    pub terms_text: Option<&'static str>,
}

impl LicensePolicy {
    pub fn acceptance_key(&self) -> String {
        format!("ModelLicenseAccepted:{}:{}", self.key, self.reviewed_at)
    }
}

fn policy_key(model_kind: &str) -> Option<&'static str> {
    #[cfg(feature = "model-catalog")]
    let from_catalog = || {
        (!crate::paths::APP_HOSTED)
            .then(|| super::catalog::find(model_kind).filter(|entry| entry.terms_required).map(|entry| entry.license.as_str()))
            .flatten()
    };
    #[cfg(not(feature = "model-catalog"))]
    let from_catalog = || None;
    super::manifest::terms_policy_for_kind(model_kind).or_else(from_catalog)
}

fn display_name(key: &str) -> &'static str {
    match key {
        "Gemma" => "Google Gemma Terms of Use",
        _ => "model license terms",
    }
}

pub fn policy_for(model_kind: &str) -> Option<LicensePolicy> {
    if super::face_grouping::is_face_kind(model_kind) {
        return Some(super::face_grouping::policy());
    }
    let (key, policy) = super::manifest::manifest().license_policies.get_key_value(policy_key(model_kind)?)?;
    policy.terms_required.then(|| LicensePolicy {
        key,
        display_name: display_name(key),
        terms_url: &policy.license_url,
        reviewed_at: &policy.reviewed_at,
        terms_text: None,
    })
}

pub fn store_path(state_root: &Path) -> PathBuf {
    state_root.join("model-licenses.json")
}

fn load(state_root: &Path) -> Result<BTreeSet<String>> {
    let path = store_path(state_root);
    match std::fs::read(&path) {
        Ok(bytes) => fileid_json::from_slice::<Vec<String>>(&bytes)
            .map(|keys| keys.into_iter().collect())
            .with_context(|| format!("parsing {}", path.display())),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(BTreeSet::new()),
        Err(error) => Err(error).with_context(|| format!("reading {}", path.display())),
    }
}

/// An unreadable record counts as not accepted.
pub fn is_accepted(state_root: &Path, policy: &LicensePolicy) -> bool {
    load(state_root).is_ok_and(|accepted| accepted.contains(&policy.acceptance_key()))
}

pub fn record(state_root: &Path, policy: &LicensePolicy) -> Result<()> {
    let mut accepted = load(state_root)?;
    if !accepted.insert(policy.acceptance_key()) {
        return Ok(());
    }
    write(state_root, &accepted)
}

fn write(state_root: &Path, accepted: &BTreeSet<String>) -> Result<()> {
    std::fs::create_dir_all(state_root).with_context(|| format!("creating {}", state_root.display()))?;
    let path = store_path(state_root);
    let temp = path.with_extension(format!("json.tmp-{}", std::process::id()));
    std::fs::write(&temp, fileid_json::to_vec(&accepted.iter().collect::<Vec<_>>())?)
        .with_context(|| format!("writing {}", temp.display()))?;
    if let Err(error) = std::fs::rename(&temp, &path) {
        let _ = std::fs::remove_file(&temp);
        return Err(error).with_context(|| format!("replacing {}", path.display()));
    }
    Ok(())
}

/// Forgets an acceptance, so the note is shown again before the next install.
pub fn revoke(state_root: &Path, policy: &LicensePolicy) -> Result<()> {
    let mut accepted = load(state_root)?;
    if !accepted.remove(&policy.acceptance_key()) {
        return Ok(());
    }
    write(state_root, &accepted)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn restricted_kinds_map_to_manifest_policies() {
        let gemma = policy_for("gemma_3_4b").unwrap();
        assert_eq!(gemma.key, "Gemma");
        assert_eq!(gemma.terms_url, "https://ai.google.dev/gemma/terms");
        assert_eq!(gemma.reviewed_at, "2026-07-16");
        assert_eq!(gemma.acceptance_key(), "ModelLicenseAccepted:Gemma:2026-07-16");
        assert_eq!(policy_for("paligemma_3b"), Some(gemma));
        assert!(policy_for("llama_runtime_cuda_x64").is_none());
        for open in ["qwen2_5_vl_7b", "mobileclip_s2", ""] {
            assert!(policy_for(open).is_none(), "{open}");
        }
    }

    #[cfg(feature = "model-catalog")]
    #[test]
    fn catalog_models_with_separate_terms_use_their_manifest_policy() {
        let gemma = policy_for("gemma_3_4b").unwrap();
        let restricted: Vec<_> = crate::models::catalog::entries().iter().filter(|entry| entry.terms_required).collect();
        assert!(!restricted.is_empty());
        for entry in restricted {
            assert_eq!(policy_for(&entry.id), Some(gemma), "{}", entry.id);
        }
        let open = crate::models::catalog::entries().iter().find(|entry| !entry.terms_required).unwrap();
        assert!(policy_for(&open.id).is_none());
    }

    #[cfg(feature = "model-catalog")]
    #[test]
    fn every_gemma_licensed_catalog_model_asks_for_the_terms_before_install() {
        let gemma: Vec<_> = crate::models::catalog::entries().iter().filter(|entry| entry.license == "Gemma").collect();
        assert!(!gemma.is_empty());
        for entry in gemma {
            assert!(entry.terms_required, "{}", entry.id);
            assert_eq!(policy_for(&entry.id).map(|policy| policy.key), Some("Gemma"), "{}", entry.id);
        }
    }

    #[test]
    fn acceptance_is_versioned_merged_and_persisted() {
        let root = std::env::temp_dir().join(format!(
            "fileid-license-{}-{}",
            std::process::id(),
            std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()
        ));
        let gemma = policy_for("gemma_3_4b").unwrap();
        assert!(!is_accepted(&root, &gemma));
        record(&root, &gemma).unwrap();
        record(&root, &gemma).unwrap();
        assert!(is_accepted(&root, &gemma));
        let stored: Vec<String> = fileid_json::from_slice(&std::fs::read(store_path(&root)).unwrap()).unwrap();
        assert_eq!(stored, ["ModelLicenseAccepted:Gemma:2026-07-16"]);
        let rereviewed = LicensePolicy { reviewed_at: "2099-01-01", ..gemma };
        assert!(!is_accepted(&root, &rereviewed));
        std::fs::write(store_path(&root), b"not json").unwrap();
        assert!(!is_accepted(&root, &gemma));
        assert!(record(&root, &gemma).is_err());
        std::fs::remove_dir_all(root).ok();
    }
}
