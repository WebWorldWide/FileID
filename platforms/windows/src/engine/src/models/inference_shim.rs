//! The tract session with engine errors. tract reports `anyhow::Error`, which cannot convert into `util::error::Error`
//! through `?` (a `From` impl would overlap the blanket one for every std error), so the model wrappers reach
//! `inference` through here. Delete with tract.

use std::path::Path;

pub use super::inference::{Dim, Dtype, Input, InputSpec, Output};
use crate::util::error::{Error, Result};

pub struct InferenceSession(super::inference::InferenceSession);

impl InferenceSession {
    pub fn load(label: &str, path: &Path, specs: &[InputSpec]) -> Result<Self> {
        super::inference::InferenceSession::load(label, path, specs).map(Self).map_err(from_tract)
    }

    pub fn input_names(&self) -> &[String] {
        self.0.input_names()
    }

    pub fn output_names(&self) -> &[String] {
        self.0.output_names()
    }

    pub fn first_input_shape(&self) -> Vec<i64> {
        self.0.first_input_shape()
    }

    pub fn run(&mut self, inputs: Vec<(&str, Input)>) -> Result<Vec<Output>> {
        self.0.run(inputs).map_err(from_tract)
    }
}

pub fn load_session(label: &str, path: &Path, specs: &[InputSpec]) -> Result<(InferenceSession, String)> {
    super::inference::load_session(label, path, specs).map(|(session, input)| (InferenceSession(session), input)).map_err(from_tract)
}

/// Keeps every anyhow context layer in the chain, so the error formats exactly as before.
fn from_tract(error: anyhow::Error) -> Error {
    Error::new(Tract(error))
}

struct Tract(anyhow::Error);

impl std::fmt::Debug for Tract {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        std::fmt::Debug::fmt(AsRef::<dyn std::error::Error>::as_ref(&self.0), f)
    }
}

impl std::fmt::Display for Tract {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        std::fmt::Display::fmt(AsRef::<dyn std::error::Error>::as_ref(&self.0), f)
    }
}

impl std::error::Error for Tract {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        self.0.source()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_tract_error_formats_as_anyhow_did() {
        let tract = || anyhow::Error::from(std::io::Error::other("bad graph")).context("compiling").context("tract model load (CLIP)");
        let ours = from_tract(tract()).context("loading CLIP");
        let theirs = tract().context("loading CLIP");
        assert_eq!(format!("{ours}"), format!("{theirs}"));
        assert_eq!(format!("{ours:#}"), format!("{theirs:#}"));
        assert_eq!(format!("{ours:?}"), format!("{theirs:?}"));
    }
}
