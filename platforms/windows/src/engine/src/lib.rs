#![allow(clippy::needless_return)]
// Without `ml` the engine process (server, commands, scan) is not built, so its helpers in shared modules have no caller.
#![cfg_attr(not(feature = "ml"), allow(dead_code))]

#[cfg(all(target_os = "macos", feature = "apple-adapters"))]
pub mod apple;
pub mod client;
pub mod commands;
#[cfg(feature = "ml")]
pub mod catalog_index;
pub mod coordinator;
pub mod db;
pub mod face_bbox;
#[cfg(feature = "http")]
pub mod downloader;
pub mod ipc;
#[cfg(feature = "ml")]
pub mod job_queue;
pub mod logging;
pub mod models;
pub mod paths;
pub mod pipeline;
pub mod platform;
pub mod scan_roots;
#[cfg(feature = "ml")]
pub mod scan_session;
#[cfg(feature = "ml")]
pub mod server;
pub mod resource_scheduler;
pub mod shell;
pub mod util;

pub use db::read;
