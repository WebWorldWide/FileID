//! Audio artist/album/title tags via the in-house `fileid-audio` reader. `extract` returns `(label, score)` pairs for `TaggedFile.tags`; the score is `None` since these are metadata facts, not model probabilities. Builds without the `audio` feature read no tags.

#[cfg(feature = "audio")]
mod container_tags;
#[cfg(feature = "audio")]
pub(crate) use container_tags::{extract, extract_structured};

#[cfg(not(feature = "audio"))]
pub(crate) fn extract(_path: &std::path::Path, _bytes: Option<&[u8]>) -> Vec<(String, Option<f32>)> {
    Vec::new()
}

#[cfg(not(feature = "audio"))]
pub(crate) fn extract_structured(_path: &std::path::Path) -> AudioTags {
    AudioTags::default()
}

/// Structured title / artist / album for Deep Analyze smart-renaming, kept SEPARATE so a name can be built ("Artist - Title"). Path-based open only; fields the container does not expose stay None.
#[derive(Default, Debug, Clone)]
pub(crate) struct AudioTags {
    pub title: Option<String>,
    pub artist: Option<String>,
    pub album: Option<String>,
}
