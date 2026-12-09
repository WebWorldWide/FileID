use serde_json as json;

#[global_allocator]
static ALLOC: bench_util::CountingAlloc = bench_util::CountingAlloc;

#[path = "../../../json_cases.rs"]
mod cases;

#[derive(serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Plan {
    pub library_root: String,
    pub moves: Vec<Move>,
}

#[derive(serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Move {
    #[serde(rename = "fileID")]
    pub file_id: i64,
    pub source: String,
    pub destination: String,
    pub category: String,
    pub tier: String,
    pub confidence: String,
    pub reason: String,
    pub content_hash: String,
    pub size_bytes: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub file_ref: Option<u64>,
    pub modified_at: f64,
}

pub fn append<T: serde::Serialize + ?Sized>(buf: &mut Vec<u8>, value: &T) {
    serde_json::to_writer(buf, value).unwrap();
}

fn main() {
    cases::main("serde_json");
}
