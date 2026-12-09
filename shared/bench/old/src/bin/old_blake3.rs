//! blake3 1.8.8 with default features (its C NEON kernel on aarch64, assembly on x86-64), as the engine used it
//! before the in-house BLAKE3.

#[path = "../../../blake3_cases.rs"]
mod cases;

pub fn hash(input: &[u8]) -> [u8; 32] {
    *blake3::hash(input).as_bytes()
}

pub struct Hasher(blake3::Hasher);

impl Hasher {
    pub fn new() -> Self {
        Self(blake3::Hasher::new())
    }

    pub fn update(&mut self, input: &[u8]) {
        self.0.update(input);
    }

    pub fn finalize(&self) -> [u8; 32] {
        *self.0.finalize().as_bytes()
    }
}

fn main() {
    cases::main("blake3");
}
