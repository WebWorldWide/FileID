use fileid_pdf::Document;
fn rss(tag: &str) {
    let out = std::process::Command::new("ps")
        .args(["-o", "rss=", "-p", &std::process::id().to_string()])
        .output()
        .unwrap();
    println!(
        "{tag}: {} MB",
        String::from_utf8_lossy(&out.stdout)
            .trim()
            .parse::<u64>()
            .unwrap()
            / 1024
    );
}
fn main() {
    let path = std::env::args().nth(1).unwrap();
    rss("start");
    let bytes = std::fs::read(path).unwrap();
    rss("read");
    let doc = Document::open(bytes).unwrap();
    rss("open");
    let n = doc.page_count().unwrap();
    rss(&format!("page_count {n}"));
    let r = doc.text_report(8 << 20).unwrap();
    rss(&format!("text {} chars", r.text.len()));
}
