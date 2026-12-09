use fileid_json as json;

#[global_allocator]
static ALLOC: bench_util::CountingAlloc = bench_util::CountingAlloc;

#[path = "../../../json_cases.rs"]
mod cases;

pub struct Plan {
    pub library_root: String,
    pub moves: Vec<Move>,
}

fileid_json::object!(Plan { library_root: "libraryRoot", moves: "moves" });

pub struct Move {
    pub file_id: i64,
    pub source: String,
    pub destination: String,
    pub category: String,
    pub tier: String,
    pub confidence: String,
    pub reason: String,
    pub content_hash: String,
    pub size_bytes: u64,
    pub file_ref: Option<u64>,
    pub modified_at: f64,
}

fileid_json::object!(Move {
    file_id: "fileID",
    source: "source",
    destination: "destination",
    category: "category",
    tier: "tier",
    confidence: "confidence",
    reason: "reason",
    content_hash: "contentHash",
    size_bytes: "sizeBytes",
    file_ref: "fileRef" [opt],
    modified_at: "modifiedAt",
});

pub fn append<T: fileid_json::ToJson + ?Sized>(buf: &mut Vec<u8>, value: &T) {
    value.write_json(buf);
}

fn main() {
    cases::main("in-house");
}
