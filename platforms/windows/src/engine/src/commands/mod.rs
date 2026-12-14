#[cfg(feature = "ml")]
pub(crate) mod bulk;
#[cfg(feature = "ml")]
pub(crate) mod deep_analyze;
#[cfg(all(target_os = "macos", feature = "apple-adapters"))]
#[cfg(feature = "ml")]
pub(crate) mod deep_analyze_mlx;
#[cfg(all(target_os = "macos", feature = "apple-adapters"))]
#[cfg(feature = "ml")]
pub(crate) mod mlx_models;
#[cfg(feature = "ml")]
pub(crate) mod deep_scope;
#[cfg(feature = "ml")]
pub(crate) mod embed;
#[cfg(feature = "ml")]
pub(crate) mod face_adapter;
#[cfg(feature = "ml")]
pub(crate) mod face_clustering;
#[cfg(feature = "ml")]
pub(crate) mod face_clustering_mac;
#[cfg(feature = "ml")]
pub mod face_extract_mac;
#[cfg(feature = "ml")]
pub(crate) mod face_grouping;
#[cfg(feature = "ml")]
pub(crate) mod face_queues;
#[cfg(feature = "ml")]
pub(crate) mod face_refresh;
#[cfg(feature = "ml")]
pub(crate) mod face_review;
#[cfg(feature = "ml")]
pub(crate) mod folder_access;
#[cfg(feature = "ml")]
pub(crate) mod person_merge;
pub(crate) mod hardware;
#[cfg(feature = "ml")]
pub(crate) mod prewarm;
#[cfg(feature = "ml")]
pub(crate) mod restructure;
#[cfg(test)]
mod restructure_plan_counts_tests;
#[cfg(feature = "ml")]
pub(crate) mod scan;
#[cfg(test)]
mod scan_cancel_tests;
#[cfg(all(test, feature = "ml"))]
mod scan_identity_tests;
#[cfg(test)]
mod terminal_flood_tests;
#[cfg(feature = "ml")]
pub(crate) mod thumbnail;
#[cfg(feature = "ml")]
pub(crate) mod trash;
#[cfg(feature = "ml")]
pub(crate) mod trash_log;
#[cfg(test)]
mod trash_batch_tests;
#[cfg(feature = "ml")]
pub(crate) mod journal_import;
#[cfg(feature = "ml")]
pub(crate) mod path_moves;
#[cfg(feature = "ml")]
pub(crate) mod wipe;

#[cfg(feature = "ml")]
pub mod catalog;
#[cfg(feature = "ml")]
pub(crate) mod catalog_search;
#[cfg(feature = "ml")]
pub(crate) mod catalog_retrieval;
#[cfg(feature = "ml")]
pub(crate) mod catalog_names;
#[cfg(feature = "ml")]
pub(crate) mod catalog_similar;

#[cfg(feature = "ml")]
pub mod catalog_takes;
#[cfg(feature = "ml")]
pub mod catalog_take_auto;
#[cfg(feature = "ml")]
pub(crate) mod take_goal;
#[cfg(feature = "ml")]
mod catalog_take_suggestions;
#[cfg(feature = "ml")]
pub(crate) mod take_grouping;
#[cfg(feature = "ml")]
pub(crate) mod timeout_retry;

#[cfg(feature = "ml")]
pub mod chat;
#[cfg(feature = "ml")]
mod chat_search;
#[cfg(feature = "ml")]
pub(crate) mod chat_commands;
#[cfg(feature = "ml")]
pub(crate) mod chat_intent;
#[cfg(feature = "ml")]
pub(crate) mod chat_facts;
#[cfg(feature = "ml")]
mod chat_actions;
#[cfg(test)]
mod chat_answers_tests;
#[cfg(feature = "ml")]
mod chat_selection;
#[cfg(feature = "ml")]
pub mod tools;
pub mod models;
pub mod roots;
#[cfg(feature = "ml")]
pub mod benchmark;
#[cfg(feature = "ml")]
pub mod timeline;
#[cfg(feature = "ml")]
mod timeline_media;
#[cfg_attr(any(not(feature = "ml"), all(target_os = "macos", feature = "apple-adapters")), allow(dead_code))]
pub(crate) mod video_export;
#[cfg_attr(not(feature = "ml"), allow(dead_code))]
mod media_recipes;
#[cfg_attr(all(target_os = "macos", feature = "apple-adapters"), allow(dead_code))]
mod mp4_copy;
#[cfg_attr(all(target_os = "macos", feature = "apple-adapters"), allow(dead_code))]
mod mkv_copy;
#[cfg_attr(all(target_os = "macos", feature = "apple-adapters"), allow(dead_code))]
mod media_native;

#[cfg(not(windows))]
#[cfg_attr(all(target_os = "macos", feature = "apple-adapters", not(feature = "ml")), allow(dead_code))]
pub(crate) fn media_frames_available() -> bool {
    media_native::frames_available()
}

#[cfg(not(windows))]
#[cfg_attr(all(target_os = "macos", feature = "apple-adapters", not(feature = "ml")), allow(dead_code))]
pub(crate) fn ffmpeg_runtime_available() -> bool {
    video_export::available()
}
