// Scan pipeline: discovery → bounded mpsc → tagging workers → bounded mpsc → dbwriter. All channels are backpressured, and ScanCoordinator's AtomicBool mirrors are checked between batches so cancellation lands within milliseconds without an actor hop per file.

pub mod archive_names;
pub(crate) mod capture_date_backfill;
pub mod decode;
pub mod discovery;
pub mod tagged;
#[cfg(feature = "ml")]
pub mod tagging;
pub mod twin_reuse;
pub mod catch_up;
#[cfg(feature = "ml")]
pub mod scan_models;
#[cfg(feature = "ml")]
pub mod batch_clip;
pub mod dbwriter;
pub mod face_clustering;
pub mod identity_clustering;
pub mod face_adapter;
#[cfg(feature = "ml")]
pub mod deep_analyze;
#[cfg(feature = "ml")]
pub(crate) mod deep_analyze_naming;
pub(crate) mod naming_context;
pub mod near_duplicate_grouping;
pub mod take_scoring;
pub mod video_scene_selection;
pub mod restructure;
pub mod restructure_apply;
#[cfg(test)]
mod restructure_case_tests;
#[cfg(test)]
mod restructure_folder_tests;
pub mod restructure_feedback;
pub mod restructure_respect;
pub mod restructure_plan;
pub mod raw_preview;
pub mod mpf_preview;
pub mod restructure_semantic;
pub mod audio_meta;
#[cfg(feature = "audio")]
#[cfg(test)]
mod decoder_fuzz_tests;
pub mod obj_render;
pub mod doc_extract;
#[cfg(feature = "own-pdf")]
pub mod own_pdf;
pub(crate) mod text_reading;
pub(crate) mod timeline_analysis;
#[cfg_attr(not(all(target_os = "macos", feature = "apple-adapters")), allow(dead_code))]
pub(crate) mod speech_passages;
