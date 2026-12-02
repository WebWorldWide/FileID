//! The engine's HNSW wrapper and snapshot code as they were on agent/modernize (instant-distance), frozen under
//! `frozen/` and built through build.rs so the benchmark times what shipped before the in-house index.
#![cfg(feature = "ann")]
#![allow(dead_code, unused_imports)]

pub mod util {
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

#[derive(Clone, Debug, serde::Deserialize, serde::Serialize)]
pub struct Entry {
    pub file_id: i64,
    pub fingerprint: String,
}
