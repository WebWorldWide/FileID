//! `mktree <root> [files]` builds a deterministic synthetic tree (default 200,000 empty files: 40 x 25 x 10 folders
//! of 20 files) for the directory-walk benchmark.

use std::fs;
use std::path::PathBuf;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let root = PathBuf::from(&args[0]);
    let files: usize = args.get(1).map_or(200_000, |v| v.parse().unwrap());
    let per_dir = 20;
    let leaf_dirs = files.div_ceil(per_dir);
    let extensions = ["jpg", "pdf", "txt", "mov", "png", "docx", "mp3", "heic"];
    let workers = 8;
    let handles: Vec<_> = (0..workers)
        .map(|worker| {
            let root = root.clone();
            std::thread::spawn(move || {
                for leaf in (worker..leaf_dirs).step_by(workers) {
                    let (a, b, c) = (leaf / 250, (leaf / 10) % 25, leaf % 10);
                    let dir = root.join(format!("a{a:02}")).join(format!("b{b:02}")).join(format!("c{c}-{leaf}"));
                    fs::create_dir_all(&dir).unwrap();
                    for index in 0..per_dir {
                        let name = format!("file-{index:02}.{}", extensions[(leaf + index) % extensions.len()]);
                        fs::write(dir.join(name), b"").unwrap();
                    }
                }
            })
        })
        .collect();
    for handle in handles {
        handle.join().unwrap();
    }
}
