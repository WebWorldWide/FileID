//! The engine's own HNSW wrapper and snapshot code, built from the engine's sources (see build.rs).
#![cfg(feature = "ann")]
#![allow(dead_code, unused_imports)]

pub mod util {
    pub mod hex {
        include!(concat!(env!("OUT_DIR"), "/hex.rs"));
    }
    pub mod sha256 {
        include!(concat!(env!("OUT_DIR"), "/sha256.rs"));
    }
    pub mod hnsw_index {
        include!(concat!(env!("OUT_DIR"), "/hnsw_index.rs"));
    }
    pub mod vector_math {
        include!(concat!(env!("OUT_DIR"), "/vector_math.rs"));
    }
}

pub mod catalog_index_snapshot {
    include!(concat!(env!("OUT_DIR"), "/catalog_index_snapshot.rs"));
}

#[derive(Clone, Debug)]
pub struct Entry {
    pub file_id: i64,
    pub fingerprint: String,
}
