//! Where each model's weights live on disk. Plain paths, so code that only needs to know whether a model is installed
//! does not link the inference stack.

use std::path::PathBuf;

use crate::util::error::Result;

pub fn clip_text() -> Result<PathBuf> {
    model_artifact("clip_text", "clip_text.onnx", "clip_text/clip_text.onnx")
}

pub fn mobileclip() -> Result<PathBuf> {
    let path = model_artifact("mobileclip_s2", "mobileclip_s2_image.onnx", "mobileclip/mobileclip_s2_image.onnx")?;
    Ok(crate::paths::installed_model_file(&path))
}

pub fn bge_text() -> Result<PathBuf> {
    model_artifact("bge_text", "bge_small.onnx", "bge_text/bge_small.onnx")
}

pub(crate) fn model_artifact(kind: &str, file_name: &str, fallback: &str) -> Result<PathBuf> {
    if let crate::models::registry::LookupResult::Found(model) = crate::models::registry::lookup_full(kind)
        && let Some(file) = model.files.iter().find(|file| file.dest.file_name().is_some_and(|name| name == file_name)) {
            return Ok(file.dest.clone());
        }
    Ok(crate::paths::models_dir()?.join(fallback))
}
