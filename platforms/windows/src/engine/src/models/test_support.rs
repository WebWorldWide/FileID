use std::path::Path;

pub(crate) fn receipt(root: &Path, value: fileid_json::Value) {
    std::fs::write(root.join("receipt.json"), fileid_json::to_vec(&value).unwrap()).unwrap();
}
