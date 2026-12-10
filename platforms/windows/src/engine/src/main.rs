use fileid_engine::util::error::Result;

fn main() -> Result<()> {
    #[cfg(all(not(windows), not(target_os = "linux"), not(feature = "apple-adapters")))]
    if let Some(code) = fileid_engine::shell::heic::run_worker_or_register() {
        std::process::exit(code);
    }
    #[cfg(all(target_os = "macos", feature = "apple-adapters"))]
    fileid_engine::apple::run_hosted();
    #[cfg(not(all(target_os = "macos", feature = "apple-adapters")))]
    fileid_engine::server::run()
}
