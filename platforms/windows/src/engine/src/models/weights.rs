//! Where each model's weights live on disk. Plain paths, so code that only needs to know whether a model is installed
//! does not link the inference stack.

use std::path::PathBuf;

use crate::util::error::Result;

pub fn clip_text() -> Result<PathBuf> {
    Ok(crate::paths::models_dir()?.join("clip_text").join("clip_text.onnx"))
}

pub fn mobileclip() -> Result<PathBuf> {
    Ok(crate::paths::installed_model_file(&crate::paths::models_dir()?.join("mobileclip").join("mobileclip_s2_image.onnx")))
}

pub fn bge_text() -> Result<PathBuf> {
    Ok(crate::paths::models_dir()?.join("bge_text").join("bge_small.onnx"))
}
