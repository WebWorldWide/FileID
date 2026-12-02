use bench_util::{load_average, quantile, record};
use std::hint::black_box;
use std::io::{Cursor, Read, Write};
use std::time::Instant;

fn xml_like(len: usize, seed: u64) -> Vec<u8> {
    let words: [&[u8]; 12] = [
        b"<w:p><w:r><w:t>", b"</w:t></w:r></w:p>", b"the ", b"quick ", b"brown ", b"fox ", b"jumps ", b"over ", b"lazy ",
        b"dog ", b"<w:rPr><w:b/></w:rPr>", b"&amp; ",
    ];
    let mut state = seed;
    let mut out = Vec::with_capacity(len + 32);
    while out.len() < len {
        state = state.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        out.extend_from_slice(words[(state >> 33) as usize % words.len()]);
        if state >> 60 == 0 {
            out.extend_from_slice(&(state >> 20).to_le_bytes()[..3]);
        }
    }
    out.truncate(len);
    out
}

fn write_archive(path: &str, entries: &[(String, Vec<u8>, bool)]) {
    let file = std::fs::File::create(path).unwrap();
    let mut writer = zip::ZipWriter::new(std::io::BufWriter::new(file));
    for (name, data, deflate) in entries {
        let method = if *deflate { zip::CompressionMethod::Deflated } else { zip::CompressionMethod::Stored };
        writer.start_file::<_, ()>(name.as_str(), zip::write::SimpleFileOptions::default().compression_method(method)).unwrap();
        writer.write_all(data).unwrap();
    }
    writer.finish().unwrap();
}

fn collect_sources(dir: &std::path::Path, out: &mut Vec<u8>, limit: usize) {
    let mut entries: Vec<_> = match std::fs::read_dir(dir) {
        Ok(read) => read.flatten().map(|entry| entry.path()).collect(),
        Err(_) => return,
    };
    entries.sort();
    for path in entries {
        if out.len() >= limit {
            return;
        }
        if path.is_dir() {
            collect_sources(&path, out, limit);
        } else if path.extension().is_some_and(|ext| ext == "rs") {
            if let Ok(bytes) = std::fs::read(&path) {
                out.extend_from_slice(&bytes);
            }
        }
    }
}

fn prepare(dir: &str) {
    std::fs::create_dir_all(dir).unwrap();
    let mut docx = vec![("[Content_Types].xml".to_string(), xml_like(1500, 1), true), ("word/document.xml".to_string(), xml_like(400_000, 2), true)];
    docx.push(("word/styles.xml".to_string(), xml_like(60_000, 3), true));
    for index in 0..25 {
        docx.push((format!("word/media/part{index}.xml"), xml_like(2000 + index * 100, 10 + index as u64), index % 3 != 0));
    }
    write_archive(&format!("{dir}/docx.zip"), &docx);
    write_archive(&format!("{dir}/big.zip"), &[("big.xml".to_string(), xml_like(128 << 20, 99), true)]);
    let mut sources = Vec::new();
    let root = std::path::PathBuf::from(std::env::var("HOME").unwrap()).join(".cargo/registry/src");
    collect_sources(&root, &mut sources, 64 << 20);
    write_archive(&format!("{dir}/text.zip"), &[("sources.txt".to_string(), sources, true)]);
    let mut state = 7u64;
    let noise: Vec<u8> = (0..32usize << 20)
        .map(|_| {
            state = state.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            (state >> 56) as u8
        })
        .collect();
    write_archive(&format!("{dir}/noise.zip"), &[("noise.bin".to_string(), noise, true)]);
    let many: Vec<(String, Vec<u8>, bool)> = (0..10_000).map(|i| (format!("dir{}/file-{i:05}.xml", i % 97), xml_like(100, i), true)).collect();
    write_archive(&format!("{dir}/many.zip"), &many);
}

fn median_rate(batches: usize, mut batch: impl FnMut() -> f64) -> f64 {
    let rates: Vec<f64> = (0..batches).map(|_| batch()).collect();
    quantile(&rates, 0.5)
}

fn main() {
    let args = bench_util::args();
    if args[0] == "prepare" {
        prepare(&args[1]);
        return;
    }
    let dir = &args[0];
    let load = load_average();
    let docx = std::fs::read(format!("{dir}/docx.zip")).unwrap();
    let big = std::fs::read(format!("{dir}/big.zip")).unwrap();
    let many = std::fs::read(format!("{dir}/many.zip")).unwrap();
    let text = std::fs::read(format!("{dir}/text.zip")).unwrap();
    let noise = std::fs::read(format!("{dir}/noise.zip")).unwrap();

    let docx_ops = median_rate(11, || {
        let start = Instant::now();
        let repeats = 300;
        for _ in 0..repeats {
            let mut archive = zip::ZipArchive::new(Cursor::new(black_box(&docx[..]))).unwrap();
            for name in ["[Content_Types].xml", "word/document.xml", "word/styles.xml"] {
                let entry = archive.by_name(name).unwrap();
                let mut buffer = Vec::new();
                entry.take(16 << 20).read_to_end(&mut buffer).unwrap();
                black_box(buffer);
            }
        }
        repeats as f64 / start.elapsed().as_secs_f64()
    });

    let small_open = median_rate(11, || {
        let start = Instant::now();
        let repeats = 20_000;
        for _ in 0..repeats {
            let archive = zip::ZipArchive::new(Cursor::new(black_box(&docx[..]))).unwrap();
            black_box(archive.len());
        }
        repeats as f64 / start.elapsed().as_secs_f64()
    });

    let list = median_rate(11, || {
        let start = Instant::now();
        let repeats = 20;
        for _ in 0..repeats {
            let archive = zip::ZipArchive::new(Cursor::new(black_box(&many[..]))).unwrap();
            let total: usize = archive.file_names().map(|name| name.map(|n| n.len()).unwrap_or(0)).sum();
            black_box(total);
        }
        repeats as f64 / start.elapsed().as_secs_f64()
    });

    let whole = median_rate(7, || {
        let start = Instant::now();
        let mut archive = zip::ZipArchive::new(Cursor::new(black_box(&big[..]))).unwrap();
        let mut entry = archive.by_index(0).unwrap();
        let mut buffer = Vec::new();
        entry.read_to_end(&mut buffer).unwrap();
        let bytes = buffer.len();
        black_box(buffer);
        bytes as f64 / start.elapsed().as_secs_f64() / 1e6
    });

    let stream = median_rate(7, || {
        let start = Instant::now();
        let mut archive = zip::ZipArchive::new(Cursor::new(black_box(&big[..]))).unwrap();
        let mut entry = archive.by_index(0).unwrap();
        let mut buffer = vec![0u8; 64 * 1024];
        let mut bytes = 0usize;
        loop {
            let count = entry.read(&mut buffer).unwrap();
            if count == 0 {
                break;
            }
            bytes += count;
            black_box(&buffer[..count]);
        }
        bytes as f64 / start.elapsed().as_secs_f64() / 1e6
    });

    let text_whole = median_rate(7, || {
        let start = Instant::now();
        let mut archive = zip::ZipArchive::new(Cursor::new(black_box(&text[..]))).unwrap();
        let mut entry = archive.by_index(0).unwrap();
        let mut buffer = Vec::new();
        entry.read_to_end(&mut buffer).unwrap();
        let bytes = buffer.len();
        black_box(buffer);
        bytes as f64 / start.elapsed().as_secs_f64() / 1e6
    });

    let text_stream = median_rate(7, || {
        let start = Instant::now();
        let mut archive = zip::ZipArchive::new(Cursor::new(black_box(&text[..]))).unwrap();
        let mut entry = archive.by_index(0).unwrap();
        let mut buffer = vec![0u8; 64 * 1024];
        let mut bytes = 0usize;
        loop {
            let count = entry.read(&mut buffer).unwrap();
            if count == 0 {
                break;
            }
            bytes += count;
            black_box(&buffer[..count]);
        }
        bytes as f64 / start.elapsed().as_secs_f64() / 1e6
    });

    let noise_whole = median_rate(7, || {
        let start = Instant::now();
        let mut archive = zip::ZipArchive::new(Cursor::new(black_box(&noise[..]))).unwrap();
        let mut entry = archive.by_index(0).unwrap();
        let mut buffer = Vec::new();
        entry.read_to_end(&mut buffer).unwrap();
        let bytes = buffer.len();
        black_box(buffer);
        bytes as f64 / start.elapsed().as_secs_f64() / 1e6
    });

    let noise_stream = median_rate(7, || {
        let start = Instant::now();
        let mut archive = zip::ZipArchive::new(Cursor::new(black_box(&noise[..]))).unwrap();
        let mut entry = archive.by_index(0).unwrap();
        let mut buffer = vec![0u8; 64 * 1024];
        let mut bytes = 0usize;
        loop {
            let count = entry.read(&mut buffer).unwrap();
            if count == 0 {
                break;
            }
            bytes += count;
            black_box(&buffer[..count]);
        }
        bytes as f64 / start.elapsed().as_secs_f64() / 1e6
    });

    record!("impl" => "zip-crate", "docx_read_ops_s" => docx_ops, "docx_open_ops_s" => small_open, "list10k_ops_s" => list,
        "inflate_whole_mb_s" => whole, "inflate_stream_mb_s" => stream, "text_whole_mb_s" => text_whole, "text_stream_mb_s" => text_stream, "noise_whole_mb_s" => noise_whole, "noise_stream_mb_s" => noise_stream, "load_start" => load, "load_end" => load_average());
}
