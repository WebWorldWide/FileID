use fileid_engine::util::error::Result;

fn main() -> Result<()> {
    #[cfg(all(not(windows), not(target_os = "linux")))]
    fileid_engine::shell::heic::run_worker_or_register();
    #[cfg(all(target_os = "macos", feature = "apple-adapters"))]
    fileid_engine::apple::run_hosted();
    #[cfg(not(all(target_os = "macos", feature = "apple-adapters")))]
    fileid_engine::server::run()
}
