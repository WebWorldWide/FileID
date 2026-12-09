//! The engine's `util::blake3`, built from the engine's source (see build.rs).
#![allow(dead_code)]

mod blake3 {
    include!(concat!(env!("OUT_DIR"), "/blake3.rs"));
}

#[path = "../../../blake3_cases.rs"]
mod cases;

pub use blake3::{Hasher, hash};

fn main() {
    cases::main("in-house");
}
