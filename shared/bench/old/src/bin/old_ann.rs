use bench_old::Entry;
use bench_old::catalog_index_snapshot::{Shape, read_graph, write_graph};
use bench_old::util::hnsw_index::{Searcher, build, build_search_index, build_with_search_limit};
use bench_util::{CountingAlloc, clustered_unit_vectors, exact_nearest, load_average, quantile, recall, record};
use std::io::Cursor;
use std::time::Instant;

#[global_allocator]
static ALLOC: CountingAlloc = CountingAlloc;

const QUERIES: usize = 200;
const K: usize = 10;
const MODEL: &str = "bench-model";

fn entry(id: usize) -> Entry {
    Entry { file_id: id as i64 + 1, fingerprint: format!("{:064x}", (id as u128).wrapping_mul(0x9E37_79B9_7F4A_7C15)) }
}

fn points(base: &[f32], dimension: usize) -> Vec<(Vec<f32>, Entry)> {
    base.chunks_exact(dimension).enumerate().map(|(id, v)| (v.to_vec(), entry(id))).collect()
}

fn main() {
    let args = bench_util::args();
    let (n, dimension, repeats): (usize, usize, usize) = (args[0].parse().unwrap(), args[1].parse().unwrap(), args[2].parse().unwrap());
    let all = clustered_unit_vectors(n + QUERIES, dimension, 7);
    let (base, queries) = all.split_at(n * dimension);
    let truth: Vec<Vec<u32>> = queries.chunks_exact(dimension).map(|q| exact_nearest(base, dimension, q, K)).collect();
    let load = load_average();

    let mut builds = Vec::new();
    for _ in 0..repeats {
        let input = points(base, dimension);
        let start = Instant::now();
        let built = build(input);
        builds.push(start.elapsed().as_secs_f64());
        drop(built);
    }
    let mut parallel = Vec::new();
    for _ in 0..repeats {
        let input = points(base, dimension);
        let start = Instant::now();
        let built = build_search_index(input, 100);
        parallel.push(start.elapsed().as_secs_f64());
        drop(built);
    }

    CountingAlloc::enable();
    let counted = build(points(base, dimension));
    let (live, peak) = (CountingAlloc::live(), CountingAlloc::peak());
    CountingAlloc::disable();
    let raw = n * dimension * 4;
    record!("impl" => "instant-distance", "kind" => "build", "n" => n, "dim" => dimension, "build_s_median" => quantile(&builds, 0.5),
        "build_s_min" => quantile(&builds, 0.0), "runs" => builds.len(), "parallel_build_s_median" => quantile(&parallel, 0.5),
        "index_bytes" => live, "build_peak_bytes" => peak, "raw_vector_bytes" => raw, "load_start" => load, "load_end" => load_average());
    drop(counted);

    let mut searcher = Searcher::default();
    for ef in [32usize, 64, 100, 200] {
        let index = build_with_search_limit(points(base, dimension), ef);
        let mut latencies = Vec::new();
        let mut recalls = Vec::new();
        for pass in 0..4 {
            for (q, truth) in queries.chunks_exact(dimension).zip(&truth) {
                let start = Instant::now();
                let found = searcher.top_k(&index, q, K);
                let micros = start.elapsed().as_secs_f64() * 1e6;
                if pass > 0 {
                    latencies.push(micros);
                }
                if pass == 3 {
                    let ids: Vec<u32> = found.iter().map(|(entry, _)| (entry.file_id - 1) as u32).collect();
                    recalls.push(recall(&ids, truth));
                }
            }
        }
        record!("impl" => "instant-distance", "kind" => "query", "n" => n, "dim" => dimension, "ef" => ef, "recall_at_10" => recalls.iter().sum::<f64>() / recalls.len() as f64,
            "p50_us" => quantile(&latencies, 0.5), "p99_us" => quantile(&latencies, 0.99), "load_end" => load_average());
    }

    let graph = build(points(base, dimension));
    let mut bytes = Vec::new();
    let (hash, written) = write_graph(&mut bytes, MODEL, dimension, &graph, &|| false).unwrap();
    let shape = Shape { model: MODEL, dimension, max_points: n + 1, ef_search: 100, valid: &|_| true };
    let mut loads = Vec::new();
    for _ in 0..repeats {
        let start = Instant::now();
        let loaded = read_graph(Cursor::new(&bytes), written, &hash, &shape).unwrap();
        loads.push(start.elapsed().as_secs_f64());
        assert_eq!(loaded.values.len(), n);
    }
    record!("impl" => "instant-distance", "kind" => "snapshot", "n" => n, "dim" => dimension, "snapshot_bytes" => bytes.len(),
        "load_s_median" => quantile(&loads, 0.5), "runs" => loads.len(), "load_end" => load_average());
}
