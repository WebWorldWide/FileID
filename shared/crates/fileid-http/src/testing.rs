//! An in-process HTTP/1.1 server for tests and benchmarks. It serves plain http and https (a throwaway test CA is in `testdata/`) on the loopback interface.

use rustls::crypto::ring;
use rustls_pki_types::pem::PemObject;
use rustls_pki_types::{CertificateDer, PrivateKeyDer};
use std::io::{Read, Write};
use std::net::{Shutdown, SocketAddr, TcpListener, TcpStream};
use std::ops::Range;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::Duration;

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
    stopped: Arc<AtomicBool>,
}

impl TestServer {
    pub async fn https(handler: impl Fn(&Request) -> Reply + Send + Sync + 'static) -> Self {
        Self::start(true, Arc::new(handler))
    }

    pub async fn http(handler: impl Fn(&Request) -> Reply + Send + Sync + 'static) -> Self {
        Self::start(false, Arc::new(handler))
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

    /// Serves each connection on its own thread.
    pub fn start(https: bool, handler: Arc<dyn Fn(&Request) -> Reply + Send + Sync>) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind test server");
        let address = listener.local_addr().expect("test server address");
        let config = https.then(server_config);
        let stats = Arc::new(Stats::default());
        let stopped = Arc::new(AtomicBool::new(false));
        let (counted, stop) = (stats.clone(), stopped.clone());
        std::thread::spawn(move || {
            for tcp in listener.incoming() {
                if stop.load(Ordering::SeqCst) {
                    return;
                }
                let Ok(tcp) = tcp else { continue };
                counted.connections.fetch_add(1, Ordering::SeqCst);
                let (handler, config, stats, stop) = (
                    handler.clone(),
                    config.clone(),
                    counted.clone(),
                    stop.clone(),
                );
                std::thread::spawn(move || {
                    let _ = tcp.set_nodelay(true);
                    match config {
                        Some(config) => {
                            let Ok(session) = rustls::ServerConnection::new(config) else {
                                return;
                            };
                            let mut tls = rustls::StreamOwned::new(session, tcp);
                            while tls.conn.is_handshaking() {
                                match tls.conn.complete_io(&mut tls.sock) {
                                    Ok((0, 0)) | Err(_) => return,
                                    Ok(_) => {}
                                }
                            }
                            serve(tls, handler, stats, &stop);
                        }
                        None => serve(tcp, handler, stats, &stop),
                    }
                });
            }
        });
        Self {
            address,
            https,
            stats,
            stopped,
        }
    }
}

impl Drop for TestServer {
    fn drop(&mut self) {
        self.stopped.store(true, Ordering::SeqCst);
        let _ = TcpStream::connect(self.address);
    }
}

fn server_config() -> Arc<rustls::ServerConfig> {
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
    Arc::new(config)
}

/// Ends the sending side the way a server closing the connection does: a TLS close_notify, then a TCP FIN.
trait Close: Read + Write {
    fn close(&mut self);
}

impl Close for TcpStream {
    fn close(&mut self) {
        let _ = self.flush();
        let _ = self.shutdown(Shutdown::Write);
    }
}

impl Close for rustls::StreamOwned<rustls::ServerConnection, TcpStream> {
    fn close(&mut self) {
        self.conn.send_close_notify();
        let _ = self.flush();
        let _ = self.sock.shutdown(Shutdown::Write);
    }
}

fn serve<S: Close>(
    mut stream: S,
    handler: Arc<dyn Fn(&Request) -> Reply + Send + Sync>,
    stats: Arc<Stats>,
    stopped: &AtomicBool,
) {
    let mut buffer: Vec<u8> = Vec::new();
    loop {
        let Some(request) = read_request(&mut stream, &mut buffer) else {
            return;
        };
        stats.requests.fetch_add(1, Ordering::SeqCst);
        let reply = handler(&request);
        if reply.stall {
            while !stopped.load(Ordering::SeqCst) {
                std::thread::sleep(Duration::from_millis(10));
            }
            return;
        }
        if let Some(raw_reply) = &reply.raw {
            let _ = stream.write_all(raw_reply);
            stream.close();
            return;
        }
        if write_reply(&mut stream, &request, &reply).is_err() || reply.close || reply.silent_close
        {
            stream.close();
            return;
        }
    }
}

fn read_request<S: Read>(stream: &mut S, buffer: &mut Vec<u8>) -> Option<Request> {
    let end = loop {
        if let Some(i) = buffer.windows(4).position(|w| w == b"\r\n\r\n") {
            break i;
        }
        let mut chunk = [0u8; 8192];
        let n = stream.read(&mut chunk).ok()?;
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
        let n = stream.read(&mut chunk).ok()?;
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

fn write_reply<S: Write>(stream: &mut S, request: &Request, reply: &Reply) -> std::io::Result<()> {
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
    stream.write_all(head.as_bytes())?;
    if request.method == "HEAD" {
        return stream.flush();
    }
    match reply.chunk_size {
        Some(size) => {
            for piece in body.chunks(size.max(1)) {
                stream.write_all(format!("{:x}\r\n", piece.len()).as_bytes())?;
                stream.write_all(piece)?;
                stream.write_all(b"\r\n")?;
            }
            stream.write_all(b"0\r\n\r\n")?;
        }
        None => stream.write_all(body)?,
    }
    stream.flush()
}
