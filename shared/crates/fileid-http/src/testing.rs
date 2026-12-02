//! An in-process HTTP/1.1 server for tests and benchmarks. It serves plain http and https (a throwaway test CA is in `testdata/`) on the loopback interface.

use rustls::crypto::ring;
use rustls_pki_types::pem::PemObject;
use rustls_pki_types::{CertificateDer, PrivateKeyDer};
use std::net::SocketAddr;
use std::ops::Range;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio::task::JoinHandle;
use tokio_rustls::TlsAcceptor;

/// The test certificate authority that signed the server certificate, valid for `localhost`, `huggingface.co`, `127.0.0.1` and `::1`.
pub const TEST_CA_PEM: &[u8] = include_bytes!("../testdata/ca.pem");
const SERVER_CERT_PEM: &[u8] = include_bytes!("../testdata/server.pem");
const SERVER_KEY_PEM: &[u8] = include_bytes!("../testdata/server.key");

#[derive(Debug, Clone)]
pub struct Request {
    pub method: String,
    pub target: String,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

impl Request {
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(n, _)| n.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.as_str())
    }

    /// The `(start, end)` of a single `Range: bytes=start-end` request; `end` is inclusive and absent for an open range.
    pub fn byte_range(&self) -> Option<(u64, Option<u64>)> {
        let spec = self.header("range")?.strip_prefix("bytes=")?;
        let (start, end) = spec.split_once('-')?;
        Some((start.parse().ok()?, end.parse().ok()))
    }
}

#[derive(Debug, Clone)]
pub enum Body {
    Bytes(Vec<u8>),
    Shared(Arc<Vec<u8>>, Range<usize>),
}

impl Body {
    fn bytes(&self) -> &[u8] {
        match self {
            Body::Bytes(b) => b,
            Body::Shared(all, range) => &all[range.clone()],
        }
    }
}

#[derive(Debug, Clone)]
pub struct Reply {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub body: Body,
    /// Send the body as a single `Transfer-Encoding: chunked` message cut into pieces of this size.
    pub chunk_size: Option<usize>,
    pub close: bool,
    /// Write these bytes verbatim, then close; the rest of the reply is ignored.
    pub raw: Option<Vec<u8>>,
    /// Read the request, then never answer.
    pub stall: bool,
    /// Close the connection after replying without announcing it, as an idle-timeout on a real server does.
    pub silent_close: bool,
}

impl Reply {
    pub fn new(status: u16, body: impl Into<Vec<u8>>) -> Self {
        Self {
            status,
            headers: Vec::new(),
            body: Body::Bytes(body.into()),
            chunk_size: None,
            close: false,
            raw: None,
            stall: false,
            silent_close: false,
        }
    }

    pub fn header(mut self, name: &str, value: &str) -> Self {
        self.headers.push((name.to_string(), value.to_string()));
        self
    }

    pub fn chunked(mut self, chunk_size: usize) -> Self {
        self.chunk_size = Some(chunk_size);
        self
    }

    pub fn closing(mut self) -> Self {
        self.close = true;
        self
    }

    pub fn silently_closing(mut self) -> Self {
        self.silent_close = true;
        self
    }

    pub fn raw(bytes: impl Into<Vec<u8>>) -> Self {
        Self {
            raw: Some(bytes.into()),
            ..Self::new(200, Vec::new())
        }
    }

    pub fn stall() -> Self {
        Self {
            stall: true,
            ..Self::new(200, Vec::new())
        }
    }
}

/// Serves `data` like a static file host: `GET`, `HEAD` and single byte ranges with `206`, `416` and `Content-Range`.
pub fn file_handler(data: Arc<Vec<u8>>) -> impl Fn(&Request) -> Reply + Send + Sync + 'static {
    move |request| {
        let total = data.len() as u64;
        let mut reply = match request.byte_range() {
            Some((start, _)) if start >= total => {
                return Reply::new(416, Vec::new())
                    .header("Content-Range", &format!("bytes */{total}"));
            }
            Some((start, end)) => {
                let end = end.map_or(total - 1, |e| e.min(total - 1));
                let mut reply = Reply::new(206, Vec::new())
                    .header("Content-Range", &format!("bytes {start}-{end}/{total}"));
                reply.body = Body::Shared(data.clone(), start as usize..end as usize + 1);
                reply
            }
            None => {
                let mut reply = Reply::new(200, Vec::new());
                reply.body = Body::Shared(data.clone(), 0..data.len());
                reply
            }
        };
        reply = reply.header("Accept-Ranges", "bytes");
        if request.method == "HEAD" {
            let length = reply.body.bytes().len();
            reply.body = Body::Bytes(Vec::new());
            reply = reply.header("Content-Length", &length.to_string());
        }
        reply
    }
}

#[derive(Default)]
pub struct Stats {
    pub connections: AtomicUsize,
    pub requests: AtomicUsize,
}

pub struct TestServer {
    address: SocketAddr,
    https: bool,
    pub stats: Arc<Stats>,
    task: JoinHandle<()>,
}

impl TestServer {
    pub async fn https(handler: impl Fn(&Request) -> Reply + Send + Sync + 'static) -> Self {
        Self::start(true, Arc::new(handler)).await
    }

    pub async fn http(handler: impl Fn(&Request) -> Reply + Send + Sync + 'static) -> Self {
        Self::start(false, Arc::new(handler)).await
    }

    /// A URL for `path` on this server using the host name `localhost`.
    pub fn url(&self, path: &str) -> String {
        format!(
            "{}://localhost:{}{path}",
            if self.https { "https" } else { "http" },
            self.address.port()
        )
    }

    pub fn port(&self) -> u16 {
        self.address.port()
    }

    async fn start(https: bool, handler: Arc<dyn Fn(&Request) -> Reply + Send + Sync>) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind test server");
        let address = listener.local_addr().expect("test server address");
        let acceptor = https.then(acceptor);
        let stats = Arc::new(Stats::default());
        let counted = stats.clone();
        let task = tokio::spawn(async move {
            loop {
                let Ok((tcp, _)) = listener.accept().await else {
                    return;
                };
                counted.connections.fetch_add(1, Ordering::SeqCst);
                let (handler, acceptor, stats) =
                    (handler.clone(), acceptor.clone(), counted.clone());
                tokio::spawn(async move {
                    let _ = tcp.set_nodelay(true);
                    match acceptor {
                        Some(acceptor) => {
                            if let Ok(tls) = acceptor.accept(tcp).await {
                                serve(tls, handler, stats).await;
                            }
                        }
                        None => serve(tcp, handler, stats).await,
                    }
                });
            }
        });
        Self {
            address,
            https,
            stats,
            task,
        }
    }
}

impl Drop for TestServer {
    fn drop(&mut self) {
        self.task.abort();
    }
}

fn acceptor() -> TlsAcceptor {
    let certs = CertificateDer::pem_slice_iter(SERVER_CERT_PEM)
        .collect::<Result<Vec<_>, _>>()
        .expect("test certificate");
    let key = PrivateKeyDer::from_pem_slice(SERVER_KEY_PEM).expect("test key");
    let config = rustls::ServerConfig::builder_with_provider(Arc::new(ring::default_provider()))
        .with_safe_default_protocol_versions()
        .expect("protocol versions")
        .with_no_client_auth()
        .with_single_cert(certs, key)
        .expect("test certificate and key match");
    TlsAcceptor::from(Arc::new(config))
}

async fn serve<S: AsyncRead + AsyncWrite + Unpin>(
    mut stream: S,
    handler: Arc<dyn Fn(&Request) -> Reply + Send + Sync>,
    stats: Arc<Stats>,
) {
    let mut buffer: Vec<u8> = Vec::new();
    loop {
        let Some(request) = read_request(&mut stream, &mut buffer).await else {
            return;
        };
        stats.requests.fetch_add(1, Ordering::SeqCst);
        let reply = handler(&request);
        if reply.stall {
            std::future::pending::<()>().await;
        }
        if let Some(raw) = &reply.raw {
            let _ = stream.write_all(raw).await;
            let _ = stream.shutdown().await;
            return;
        }
        if write_reply(&mut stream, &request, &reply).await.is_err()
            || reply.close
            || reply.silent_close
        {
            let _ = stream.shutdown().await;
            return;
        }
    }
}

async fn read_request<S: AsyncRead + Unpin>(
    stream: &mut S,
    buffer: &mut Vec<u8>,
) -> Option<Request> {
    let end = loop {
        if let Some(i) = buffer.windows(4).position(|w| w == b"\r\n\r\n") {
            break i;
        }
        let mut chunk = [0u8; 8192];
        let n = stream.read(&mut chunk).await.ok()?;
        if n == 0 {
            return None;
        }
        buffer.extend_from_slice(&chunk[..n]);
    };
    let head = String::from_utf8_lossy(&buffer[..end]).into_owned();
    let mut lines = head.split("\r\n");
    let mut first = lines.next()?.split(' ');
    let (method, target) = (first.next()?.to_string(), first.next()?.to_string());
    let headers: Vec<(String, String)> = lines
        .filter_map(|l| l.split_once(':'))
        .map(|(n, v)| (n.trim().to_string(), v.trim().to_string()))
        .collect();
    let length = headers
        .iter()
        .find(|(n, _)| n.eq_ignore_ascii_case("content-length"))
        .and_then(|(_, v)| v.parse::<usize>().ok())
        .unwrap_or(0);
    buffer.drain(..end + 4);
    while buffer.len() < length {
        let mut chunk = [0u8; 65536];
        let n = stream.read(&mut chunk).await.ok()?;
        if n == 0 {
            return None;
        }
        buffer.extend_from_slice(&chunk[..n]);
    }
    let body = buffer.drain(..length).collect();
    Some(Request {
        method,
        target,
        headers,
        body,
    })
}

async fn write_reply<S: AsyncWrite + Unpin>(
    stream: &mut S,
    request: &Request,
    reply: &Reply,
) -> std::io::Result<()> {
    let body = reply.body.bytes();
    let mut head = format!("HTTP/1.1 {} Test\r\n", reply.status);
    for (name, value) in &reply.headers {
        head.push_str(&format!("{name}: {value}\r\n"));
    }
    let explicit_length = reply
        .headers
        .iter()
        .any(|(n, _)| n.eq_ignore_ascii_case("content-length"));
    match reply.chunk_size {
        Some(_) => head.push_str("Transfer-Encoding: chunked\r\n"),
        None if !explicit_length => head.push_str(&format!("Content-Length: {}\r\n", body.len())),
        None => {}
    }
    if reply.close {
        head.push_str("Connection: close\r\n");
    }
    head.push_str("\r\n");
    stream.write_all(head.as_bytes()).await?;
    if request.method == "HEAD" {
        return stream.flush().await;
    }
    match reply.chunk_size {
        Some(size) => {
            for piece in body.chunks(size.max(1)) {
                stream
                    .write_all(format!("{:x}\r\n", piece.len()).as_bytes())
                    .await?;
                stream.write_all(piece).await?;
                stream.write_all(b"\r\n").await?;
            }
            stream.write_all(b"0\r\n\r\n").await?;
        }
        None => stream.write_all(body).await?,
    }
    stream.flush().await
}
