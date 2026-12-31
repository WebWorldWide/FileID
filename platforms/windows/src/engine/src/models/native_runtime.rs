use std::{io::Read, path::{Path, PathBuf}, sync::{Arc, atomic::{AtomicBool, Ordering}}};
use crate::util::error::{bail, format_err, Context, Result};
use crate::resource_scheduler::{Demand, ResourceScheduler};
use super::native_admission::{reserve_host, HostAdmissionError};

#[cfg(all(test, feature = "embedded-llm-only"))]
#[fileid_rt::test]
async fn embedded_build_never_discovers_external_runners() {
    assert!(!llama_server_available());
    for (name, setting) in [("llama-server", "FILEID_LLAMA_SERVER"), ("llama-mtmd-cli", "FILEID_LLAMA_CLI")] {
        assert!(candidates(name, setting, Arc::new(AtomicBool::new(false))).await.unwrap().is_empty());
    }
}

struct AbandonedValidation(Arc<AtomicBool>);
impl Drop for AbandonedValidation { fn drop(&mut self) { self.0.store(true, Ordering::Relaxed); } }

pub(crate) fn validate_binary(path: &Path) -> Result<PathBuf> {
    validate_component(path, true)
}

fn validate_component(path: &Path, allow_launcher: bool) -> Result<PathBuf> {
    if !path.is_absolute() { bail!("Installed runtime path must be absolute"); }
    let path = std::fs::canonicalize(path).context("resolve installed native runtime")?;
    let meta = std::fs::metadata(&path).context("stat installed native runtime")?;
    // The pinned Windows b12774 server delegates to a sibling DLL via a 10 KiB launcher.
    let launcher = cfg!(windows) && allow_launcher && meta.len() < 20_000
        && path.file_name().is_some_and(|name| name.eq_ignore_ascii_case("llama-server.exe"));
    let minimum = if launcher { 8192 } else { 20_000 };
    if !meta.is_file() || !(minimum..=200_000_000).contains(&meta.len()) { bail!("Native runtime has invalid file size/type"); }
    let mut file = std::fs::File::open(&path)?; let mut header = [0; 64]; file.read_exact(&mut header)?;
    #[cfg(windows)] {
        use std::io::{Seek, SeekFrom};
        if &header[..2] != b"MZ" { bail!("Native runtime is not Windows PE"); }
        let offset = u32::from_le_bytes(header[60..64].try_into().unwrap()) as u64;
        if offset < 64 || offset.saturating_add(6) > meta.len() { bail!("Native runtime PE offset is invalid"); }
        file.seek(SeekFrom::Start(offset))?; let mut pe = [0; 6]; file.read_exact(&mut pe)?;
        let machine = if cfg!(target_arch = "aarch64") { 0xaa64 } else { 0x8664 };
        if &pe[..4] != b"PE\0\0" || u16::from_le_bytes([pe[4], pe[5]]) != machine { bail!("Native runtime PE architecture is incompatible"); }
    }
    #[cfg(target_os = "linux")] {
        let machine = if cfg!(target_arch = "aarch64") { 183 } else { 62 };
        if &header[..4] != b"\x7fELF" || header[4] != 2 || header[5] != 1 || u16::from_le_bytes([header[18], header[19]]) != machine { bail!("Native runtime is not host-compatible 64-bit ELF"); }
    }
    #[cfg(target_os = "macos")] {
        let cpu = if cfg!(target_arch = "aarch64") { 0x0100000c } else { 0x01000007 };
        if header[..4] != [0xcf, 0xfa, 0xed, 0xfe] || u32::from_le_bytes(header[4..8].try_into().unwrap()) != cpu { bail!("Native runtime is not host-compatible thin64 Mach-O"); }
    }
    #[cfg(unix)] {
        use std::os::unix::fs::PermissionsExt;
        if meta.permissions().mode() & 0o111 == 0 { bail!("Native runtime is not executable"); }
    }
    if launcher {
        let sibling = path.with_file_name("llama-server-impl.dll");
        let resolved = validate_component(&sibling, false).context("validate llama-server implementation")?;
        if resolved.parent() != path.parent() { bail!("Native runtime implementation is outside its bundle"); }
    }
    Ok(path)
}
pub(crate) fn discover_at(root: &Path, application_dir: Option<&Path>, name: &str, configured: Option<PathBuf>) -> Result<Vec<PathBuf>> {
    if let Some(configured) = configured { return validate_binary(&configured).map(|p| vec![p]); }
    let suffix = if cfg!(windows) { ".exe" } else { "" };
    let mut dirs = vec![root.join("llama.cpp")];
    if let Some(application_dir) = application_dir {
        dirs.push(application_dir.join("RuntimeBundles/llama.cpp"));
        #[cfg(not(windows))]
        if let Some(prefix) = application_dir.parent() { dirs.push(prefix.join("lib/fileid/llama.cpp")); }
    }
    let mut result = Vec::new();
    for dir in dirs {
        for path in [dir.join(format!("{name}{suffix}")), dir.join("bin").join(format!("{name}{suffix}"))] {
            if let Ok(path) = validate_binary(&path) && !result.contains(&path) { result.push(path); }
        }
    }
    Ok(result)
}
pub fn llama_server_available() -> bool {
    if cfg!(feature = "embedded-llm-only") { return false; }
    let Ok(root) = crate::paths::models_dir() else { return false };
    let application = std::env::current_exe().ok().and_then(|exe| exe.parent().map(Path::to_owned));
    let configured = std::env::var_os("FILEID_LLAMA_SERVER").map(PathBuf::from);
    discover_at(&root, application.as_deref(), "llama-server", configured).is_ok_and(|paths| !paths.is_empty())
}
pub(crate) async fn candidates(name: &'static str, setting: &'static str, cancel: Arc<AtomicBool>) -> Result<Vec<PathBuf>> {
    if cfg!(feature = "embedded-llm-only") { return Ok(Vec::new()); }
    let root = crate::paths::models_dir().map_err(HostAdmissionError)?;
    let application = std::env::current_exe().map_err(|error| HostAdmissionError(error.into()))?.parent().map(Path::to_owned);
    let configured = std::env::var_os(setting).map(PathBuf::from);
    let resources = reserve_host(ResourceScheduler::shared(), Demand { memory_mb: 16, cpu: 1, io: 1 }, cancel.clone()).await?;
    let abandoned = Arc::new(AtomicBool::new(false));
    let _guard = AbandonedValidation(abandoned.clone());
    fileid_rt::task::spawn_blocking(move || {
        let _resources = resources;
        let cancelled = || cancel.load(Ordering::Relaxed) || abandoned.load(Ordering::Relaxed);
        if cancelled() { bail!("Native runtime validation cancelled"); }
        let result = discover_at(&root, application.as_deref(), name, configured);
        if cancelled() { bail!("Native runtime validation cancelled"); }
        result
    }).await.map_err(|error| HostAdmissionError(format_err!(error)))?.map_err(|error| HostAdmissionError(error.context(setting)).into())
}
