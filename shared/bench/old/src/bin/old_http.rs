use bench_util::{cpu_seconds, load_average, peak_rss_bytes, quantile, record};
use reqwest::{Certificate, Client, redirect};
use std::time::Instant;

fn client(pem: &[u8]) -> Client {
    Client::builder()
        .tls_built_in_root_certs(false)
        .add_root_certificate(Certificate::from_pem(pem).unwrap())
        .redirect(redirect::Policy::none())
        .no_proxy()
        .http1_only()
        .build()
        .unwrap()
}

async fn download(client: &Client, url: &str, range: Option<(u64, u64)>) -> u64 {
    let mut request = client.get(url);
    if let Some((start, end)) = range {
        request = request.header("range", format!("bytes={start}-{end}"));
    }
    let mut response = request.send().await.unwrap();
    assert!(response.status().is_success());
    let mut total = 0;
    while let Some(chunk) = response.chunk().await.unwrap() {
        total += chunk.len() as u64;
    }
    total
}

#[tokio::main]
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
            record!("impl" => "reqwest", "mode" => "setup", "client_build_ms" => quantile(&build, 0.5), "fresh_connection_request_ms" => quantile(&first, 0.5),
                "fresh_connection_request_p99_ms" => quantile(&first, 0.99), "reused_connection_request_ms" => quantile(&warm, 0.5), "runs" => build.len(),
                "load_start" => load, "load_end" => load_average());
        }
        mode @ ("single" | "ranged4") => {
            let client = client(&pem);
            let (cpu, start) = (cpu_seconds(), Instant::now());
            let total = if mode == "single" {
                download(&client, &url, None).await
            } else {
                let part = size / 4;
                let tasks: Vec<_> = (0..4u64)
                    .map(|i| {
                        let (client, url) = (client.clone(), url.clone());
                        let end = if i == 3 { size - 1 } else { (i + 1) * part - 1 };
                        tokio::spawn(async move { download(&client, &url, Some((i * part, end))).await })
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
            record!("impl" => "reqwest", "mode" => mode, "bytes" => total, "seconds" => seconds, "mib_s" => total as f64 / seconds / 1048576.0,
                "cpu_s" => cpu, "cpu_s_per_gib" => cpu / gib, "peak_rss_bytes" => peak_rss_bytes(), "load_start" => load, "load_end" => load_average());
        }
        other => panic!("unknown mode {other}"),
    }
}
