use bench_util::{cpu_seconds, load_average, peak_rss_bytes, quantile, record};
use fileid_http::{Client, RedirectPolicy, TrustRoots};
use std::time::Instant;

fn client(pem: &[u8]) -> Client {
    Client::builder()
        .trust_roots(TrustRoots::from_pem([pem]).unwrap())
        .redirect(RedirectPolicy::none())
        .no_proxy()
        .build()
        .unwrap()
}

async fn download(client: &Client, url: &str, range: Option<(u64, u64)>) -> u64 {
    let mut request = client.get(url);
    if let Some((start, end)) = range {
        request = request.header("range", &format!("bytes={start}-{end}"));
    }
    let mut response = request.send().await.unwrap();
    assert!(response.status().is_success());
    let mut total = 0;
    while let Some(chunk) = response.chunk().await.unwrap() {
        total += chunk.len() as u64;
    }
    total
}

/// The engine's download path: the body streams on one blocking-pool thread.
fn download_blocking(client: &Client, url: &str, range: Option<(u64, u64)>) -> u64 {
    let mut request = client.get(url);
    if let Some((start, end)) = range {
        request = request.header("range", &format!("bytes={start}-{end}"));
    }
    let mut response = request.send_blocking().unwrap();
    assert!(response.status().is_success());
    let mut total = 0;
    while let Some(chunk) = response.chunk_blocking().unwrap() {
        total += chunk.len() as u64;
    }
    total
}

#[fileid_rt::main]
async fn main() {
    let args = bench_util::args();
    let (url, pem, mode, size) = (args[0].clone(), std::fs::read(&args[1]).unwrap(), args[2].clone(), args[3].parse::<u64>().unwrap());
    let load = load_average();
    match mode.as_str() {
        "setup" => {
            let (mut build, mut first, mut warm) = (Vec::new(), Vec::new(), Vec::new());
            for _ in 0..31 {
                let start = Instant::now();
                let client = client(&pem);
                build.push(start.elapsed().as_secs_f64() * 1e3);
                let start = Instant::now();
                client.head(&url).send().await.unwrap();
                first.push(start.elapsed().as_secs_f64() * 1e3);
                let start = Instant::now();
                client.head(&url).send().await.unwrap();
                warm.push(start.elapsed().as_secs_f64() * 1e3);
            }
            record!("impl" => "fileid-http", "mode" => "setup", "client_build_ms" => quantile(&build, 0.5), "fresh_connection_request_ms" => quantile(&first, 0.5),
                "fresh_connection_request_p99_ms" => quantile(&first, 0.99), "reused_connection_request_ms" => quantile(&warm, 0.5), "runs" => build.len(),
                "load_start" => load, "load_end" => load_average());
        }
        mode @ ("single" | "single_blocking" | "ranged4") => {
            let client = client(&pem);
            let (cpu, start) = (cpu_seconds(), Instant::now());
            let total = if mode == "single" {
                download(&client, &url, None).await
            } else if mode == "single_blocking" {
                let (client, url) = (client.clone(), url.clone());
                fileid_rt::task::spawn_blocking(move || download_blocking(&client, &url, None)).await.unwrap()
            } else {
                let part = size / 4;
                let tasks: Vec<_> = (0..4u64)
                    .map(|i| {
                        let (client, url) = (client.clone(), url.clone());
                        let end = if i == 3 { size - 1 } else { (i + 1) * part - 1 };
                        fileid_rt::task::spawn_blocking(move || download_blocking(&client, &url, Some((i * part, end))))
                    })
                    .collect();
                let mut total = 0;
                for task in tasks {
                    total += task.await.unwrap();
                }
                total
            };
            let (seconds, cpu) = (start.elapsed().as_secs_f64(), cpu_seconds() - cpu);
            assert_eq!(total, size);
            let gib = total as f64 / (1u64 << 30) as f64;
            record!("impl" => "fileid-http", "mode" => mode, "bytes" => total, "seconds" => seconds, "mib_s" => total as f64 / seconds / 1048576.0,
                "cpu_s" => cpu, "cpu_s_per_gib" => cpu / gib, "peak_rss_bytes" => peak_rss_bytes(), "load_start" => load, "load_end" => load_average());
        }
        other => panic!("unknown mode {other}"),
    }
}
