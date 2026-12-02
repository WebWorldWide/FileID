use bench_util::{load_average, quantile, record};
use std::hint::black_box;
use std::io::{Cursor, Read};
use std::time::Instant;

fn median_rate(batches: usize, mut batch: impl FnMut() -> f64) -> f64 {
    let rates: Vec<f64> = (0..batches).map(|_| batch()).collect();
    quantile(&rates, 0.5)
}

fn main() {
    let args = bench_util::args();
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
            let mut archive = fileid_zip::Archive::new(Cursor::new(black_box(&docx[..])), &fileid_zip::Limits::default()).unwrap();
            for name in ["[Content_Types].xml", "word/document.xml", "word/styles.xml"] {
                let index = archive.index_of(name).unwrap();
                black_box(archive.read_entry(index, 16 << 20).unwrap());
            }
        }
        repeats as f64 / start.elapsed().as_secs_f64()
    });

    let small_open = median_rate(11, || {
        let start = Instant::now();
        let repeats = 20_000;
        for _ in 0..repeats {
            let archive = fileid_zip::Archive::new(Cursor::new(black_box(&docx[..])), &fileid_zip::Limits::default()).unwrap();
            black_box(archive.len());
        }
        repeats as f64 / start.elapsed().as_secs_f64()
    });

    let list = median_rate(11, || {
        let start = Instant::now();
        let repeats = 20;
        for _ in 0..repeats {
            let archive = fileid_zip::Archive::new(Cursor::new(black_box(&many[..])), &fileid_zip::Limits::default()).unwrap();
            let total: usize = archive.entries().map(|entry| entry.name().len()).sum();
            black_box(total);
        }
        repeats as f64 / start.elapsed().as_secs_f64()
    });

    let whole = median_rate(7, || {
        let start = Instant::now();
        let mut archive = fileid_zip::Archive::new(Cursor::new(black_box(&big[..])), &fileid_zip::Limits::default()).unwrap();
        let buffer = archive.read_entry(0, u64::MAX).unwrap();
        let bytes = buffer.len();
        black_box(buffer);
        bytes as f64 / start.elapsed().as_secs_f64() / 1e6
    });

    let stream = median_rate(7, || {
        let start = Instant::now();
        let mut archive = fileid_zip::Archive::new(Cursor::new(black_box(&big[..])), &fileid_zip::Limits::default()).unwrap();
        let mut entry = archive.open(0).unwrap();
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
        let mut archive = fileid_zip::Archive::new(Cursor::new(black_box(&text[..])), &fileid_zip::Limits::default()).unwrap();
        let buffer = archive.read_entry(0, u64::MAX).unwrap();
        let bytes = buffer.len();
        black_box(buffer);
        bytes as f64 / start.elapsed().as_secs_f64() / 1e6
    });

    let text_stream = median_rate(7, || {
        let start = Instant::now();
        let mut archive = fileid_zip::Archive::new(Cursor::new(black_box(&text[..])), &fileid_zip::Limits::default()).unwrap();
        let mut entry = archive.open(0).unwrap();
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
        let mut archive = fileid_zip::Archive::new(Cursor::new(black_box(&noise[..])), &fileid_zip::Limits::default()).unwrap();
        let buffer = archive.read_entry(0, u64::MAX).unwrap();
        let bytes = buffer.len();
        black_box(buffer);
        bytes as f64 / start.elapsed().as_secs_f64() / 1e6
    });

    let noise_stream = median_rate(7, || {
        let start = Instant::now();
        let mut archive = fileid_zip::Archive::new(Cursor::new(black_box(&noise[..])), &fileid_zip::Limits::default()).unwrap();
        let mut entry = archive.open(0).unwrap();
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

    record!("impl" => "in-house", "docx_read_ops_s" => docx_ops, "docx_open_ops_s" => small_open, "list10k_ops_s" => list,
        "inflate_whole_mb_s" => whole, "inflate_stream_mb_s" => stream, "text_whole_mb_s" => text_whole, "text_stream_mb_s" => text_stream, "noise_whole_mb_s" => noise_whole, "noise_stream_mb_s" => noise_stream, "load_start" => load, "load_end" => load_average());
}
