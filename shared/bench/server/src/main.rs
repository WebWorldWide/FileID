//! `bench-server <cert.pem> <key.pem> <bytes> [MiB/s]` prints `PORT <n>` once listening, then serves a synthetic file of
//! `<bytes>` bytes at any path over HTTPS/1.1 with keep-alive, HEAD, and single-range GET. With a rate, each connection
//! sends 64 KiB bursts paced to that rate, so a client sees a slow link's small, spread-out reads without its noise.

use rustls::ServerConfig;
use rustls::crypto::ring;
use rustls_pki_types::pem::PemObject;
use rustls_pki_types::{CertificateDer, PrivateKeyDer};
use std::sync::Arc;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio_rustls::TlsAcceptor;

const BLOCK: usize = 256 * 1024;
const PACE_BURST: usize = 64 * 1024;

#[tokio::main]
async fn main() {
    let args: Vec<String> = std::env::args().collect();
    let certs: Vec<CertificateDer<'static>> = CertificateDer::pem_file_iter(&args[1]).unwrap().map(Result::unwrap).collect();
    let key = PrivateKeyDer::from_pem_file(&args[2]).unwrap();
    let size: u64 = args[3].parse().unwrap();
    let pace = args.get(4).map(|rate| PACE_BURST as f64 / (rate.parse::<f64>().unwrap() * 1048576.0));
    let mut config = ServerConfig::builder_with_provider(Arc::new(ring::default_provider()))
        .with_safe_default_protocol_versions()
        .unwrap()
        .with_no_client_auth()
        .with_single_cert(certs, key)
        .unwrap();
    config.alpn_protocols = vec![b"http/1.1".to_vec()];
    let acceptor = TlsAcceptor::from(Arc::new(config));
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    println!("PORT {}", listener.local_addr().unwrap().port());
    let block: Arc<Vec<u8>> = Arc::new((0..BLOCK).map(|i| (i.wrapping_mul(2654435761) >> 11) as u8).collect());
    loop {
        let (stream, _) = listener.accept().await.unwrap();
        let _ = stream.set_nodelay(true);
        let (acceptor, block) = (acceptor.clone(), block.clone());
        tokio::spawn(async move {
            if let Ok(tls) = acceptor.accept(stream).await {
                let _ = serve(tls, size, &block, pace).await;
            }
        });
    }
}

async fn serve<S: AsyncReadExt + AsyncWriteExt + Unpin>(mut stream: S, size: u64, block: &[u8], pace: Option<f64>) -> std::io::Result<()> {
    let mut buffer = Vec::new();
    loop {
        let head_end = loop {
            if let Some(at) = buffer.windows(4).position(|w| w == b"\r\n\r\n") {
                break at + 4;
            }
            let mut chunk = [0u8; 4096];
            let n = stream.read(&mut chunk).await?;
            if n == 0 {
                return Ok(());
            }
            buffer.extend_from_slice(&chunk[..n]);
        };
        let head = String::from_utf8_lossy(&buffer[..head_end]).into_owned();
        buffer.drain(..head_end);
        let is_head = head.starts_with("HEAD ");
        let range = head.lines().find_map(|line| {
            let (name, value) = line.split_once(':')?;
            if !name.eq_ignore_ascii_case("range") {
                return None;
            }
            let spec = value.trim().strip_prefix("bytes=")?;
            let (start, end) = spec.split_once('-')?;
            let start: u64 = start.parse().ok()?;
            let end = if end.is_empty() { size - 1 } else { end.parse::<u64>().ok()?.min(size - 1) };
            Some((start, end))
        });
        let (status, _, length, extra) = match range {
            Some((start, end)) if start <= end => (
                "206 Partial Content",
                start,
                end - start + 1,
                format!("Content-Range: bytes {start}-{end}/{size}\r\n"),
            ),
            _ => ("200 OK", 0, size, String::new()),
        };
        let header = format!("HTTP/1.1 {status}\r\nContent-Length: {length}\r\nAccept-Ranges: bytes\r\nContent-Type: application/octet-stream\r\n{extra}\r\n");
        stream.write_all(header.as_bytes()).await?;
        if !is_head {
            let (mut remaining, started, mut sent) = (length, tokio::time::Instant::now(), 0u64);
            let burst = if pace.is_some() { PACE_BURST } else { block.len() };
            while remaining > 0 {
                let n = remaining.min(burst as u64) as usize;
                stream.write_all(&block[..n]).await?;
                if let Some(seconds) = pace {
                    stream.flush().await?;
                    sent += 1;
                    tokio::time::sleep_until(started + std::time::Duration::from_secs_f64(seconds * sent as f64)).await;
                }
                remaining -= n as u64;
            }
        }
        stream.flush().await?;
    }
}
