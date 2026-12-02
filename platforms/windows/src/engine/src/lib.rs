#![allow(clippy::needless_return)]

#[cfg(all(target_os = "macos", feature = "apple-adapters"))]
pub mod apple;
pub mod client;
pub mod commands;
pub mod catalog_index;
pub mod coordinator;
pub mod db;
pub mod face_bbox;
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
pub mod scan_session;
#[cfg(feature = "ml")]
pub mod server;
pub mod resource_scheduler;
pub mod shell;
pub mod util;

pub use db::read;
