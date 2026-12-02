use crate::error::{Error, Phase, ProtocolError, Result};
use crate::head::{Head, MAX_INTERIM_RESPONSES, is_interim, parse_head};
use crate::proxy::ProxyTarget;
use crate::url::{Scheme, Url};
use std::future::Future;
use std::io;
use std::net::SocketAddr;
use std::pin::Pin;
use std::task::{Context, Poll};
use std::time::{Duration, Instant};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, ReadBuf};
use tokio::net::TcpStream;
use tokio_rustls::TlsConnector;
use tokio_rustls::client::TlsStream;

const READ_RESERVE: usize = 32 * 1024;
const PER_ADDRESS_CONNECT_TIMEOUT: Duration = Duration::from_secs(5);

/// Time limits for one request: each read or write may take at most `read_timeout`, and the whole request at most until `deadline`.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Limits {
    pub read_timeout: Option<Duration>,
    pub deadline: Option<Instant>,
}

impl Limits {
    pub async fn run<T>(
        &self,
        phase: Phase,
        operation: impl Future<Output = io::Result<T>>,
    ) -> Result<T> {
        let remaining = self
            .deadline
            .map(|d| d.saturating_duration_since(Instant::now()));
        let (budget, limited_by_deadline) = match (self.read_timeout, remaining) {
            (Some(read), Some(rest)) if rest < read => (Some(rest), true),
            (Some(read), _) => (Some(read), false),
            (None, Some(rest)) => (Some(rest), true),
            (None, None) => (None, false),
        };
        let outcome = match budget {
            Some(budget) => tokio::time::timeout(budget, operation).await.map_err(|_| {
                Error::Timeout(if limited_by_deadline {
                    Phase::Total
                } else {
                    phase
                })
            })?,
            None => operation.await,
        };
        outcome.map_err(Error::Io)
    }
}

pub(crate) enum Io {
    Plain(TcpStream),
    Tls(Box<TlsStream<TcpStream>>),
}

impl AsyncRead for Io {
    fn poll_read(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        match &mut *self {
            Io::Plain(s) => Pin::new(s).poll_read(cx, buf),
            Io::Tls(s) => Pin::new(s).poll_read(cx, buf),
        }
    }
}

impl AsyncWrite for Io {
    fn poll_write(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<io::Result<usize>> {
        match &mut *self {
            Io::Plain(s) => Pin::new(s).poll_write(cx, buf),
            Io::Tls(s) => Pin::new(s).poll_write(cx, buf),
        }
    }

    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        match &mut *self {
            Io::Plain(s) => Pin::new(s).poll_flush(cx),
            Io::Tls(s) => Pin::new(s).poll_flush(cx),
        }
    }

    fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        match &mut *self {
            Io::Plain(s) => Pin::new(s).poll_shutdown(cx),
            Io::Tls(s) => Pin::new(s).poll_shutdown(cx),
        }
    }
}

/// A connection with a read buffer that holds bytes received but not yet consumed.
pub(crate) struct Conn {
    io: Io,
    buf: Vec<u8>,
    start: usize,
}

impl Conn {
    fn new(io: Io) -> Self {
        Self {
            io,
            buf: Vec::new(),
            start: 0,
        }
    }

    pub fn buffered(&self) -> &[u8] {
        &self.buf[self.start..]
    }

    pub fn consume(&mut self, n: usize) {
        self.start += n;
    }

    pub async fn fill(&mut self) -> io::Result<usize> {
        if self.start == self.buf.len() {
            self.buf.clear();
            self.start = 0;
        } else if self.start >= READ_RESERVE {
            self.buf.drain(..self.start);
            self.start = 0;
        }
        self.buf.reserve(READ_RESERVE);
        self.io.read_buf(&mut self.buf).await
    }

    pub async fn read_into(&mut self, out: &mut Vec<u8>, at_most: usize) -> io::Result<usize> {
        (&mut self.io).take(at_most as u64).read_buf(out).await
    }

    pub async fn write_all(&mut self, bytes: &[u8]) -> io::Result<()> {
        self.io.write_all(bytes).await
    }

    pub async fn flush(&mut self) -> io::Result<()> {
        self.io.flush().await
    }

    fn into_tcp(self) -> Result<TcpStream> {
        match self.io {
            Io::Plain(tcp) if self.buf.len() == self.start => Ok(tcp),
            _ => Err(Error::Proxy(
                "proxy sent data after its CONNECT reply".into(),
            )),
        }
    }

    /// Reads one final response head, skipping interim (1xx) responses.
    pub async fn read_head(&mut self, limits: &Limits) -> Result<Head> {
        let mut interim = 0;
        let mut received = false;
        loop {
            if let Some((head, used)) = parse_head(self.buffered())? {
                self.consume(used);
                if !is_interim(head.status) {
                    return Ok(head);
                }
                interim += 1;
                if interim > MAX_INTERIM_RESPONSES {
                    return Err(ProtocolError::UnexpectedInterim.into());
                }
                received = true;
                continue;
            }
            received |= !self.buffered().is_empty();
            if limits.run(Phase::Read, self.fill()).await? == 0 {
                return Err(if received {
                    Error::Io(io::ErrorKind::UnexpectedEof.into())
                } else {
                    ProtocolError::ConnectionClosed.into()
                });
            }
        }
    }
}

pub(crate) async fn connect(
    url: &Url,
    proxy: Option<&ProxyTarget>,
    tls: &TlsConnector,
    timeout: Duration,
) -> Result<Conn> {
    match tokio::time::timeout(timeout, Box::pin(connect_inner(url, proxy, tls))).await {
        Ok(result) => result,
        Err(_) => Err(Error::Timeout(Phase::Connect)),
    }
}

async fn connect_inner(url: &Url, proxy: Option<&ProxyTarget>, tls: &TlsConnector) -> Result<Conn> {
    let (host, port) = proxy.map_or((url.host(), url.port()), |p| (p.host.as_str(), p.port));
    let tcp = tcp_connect(host, port).await.map_err(Error::Connect)?;
    tcp.set_nodelay(true).map_err(Error::Connect)?;
    let tcp = match proxy {
        Some(proxy) if url.scheme() == Scheme::Https => tunnel(tcp, url, proxy).await?,
        _ => tcp,
    };
    if url.scheme() == Scheme::Http {
        return Ok(Conn::new(Io::Plain(tcp)));
    }
    let name = rustls_pki_types::ServerName::try_from(url.host().to_string())
        .map_err(|e| Error::InvalidUrl(format!("bad TLS server name: {e}")))?;
    let stream = tls.connect(name, tcp).await.map_err(Error::Connect)?;
    Ok(Conn::new(Io::Tls(Box::new(stream))))
}

async fn tcp_connect(host: &str, port: u16) -> io::Result<TcpStream> {
    let resolved: Vec<SocketAddr> = tokio::net::lookup_host((host, port)).await?.collect();
    let (v6, v4): (Vec<SocketAddr>, Vec<SocketAddr>) =
        resolved.iter().copied().partition(SocketAddr::is_ipv6);
    let (first, second) = if resolved.first().is_some_and(SocketAddr::is_ipv6) {
        (v6, v4)
    } else {
        (v4, v6)
    };
    let mut ordered = Vec::with_capacity(resolved.len());
    for i in 0..first.len().max(second.len()) {
        ordered.extend(first.get(i).into_iter().chain(second.get(i)).copied());
    }
    let mut last_error = io::Error::new(
        io::ErrorKind::NotFound,
        "host name did not resolve to any address",
    );
    for (index, address) in ordered.iter().enumerate() {
        let attempt = TcpStream::connect(*address);
        let outcome = if index + 1 == ordered.len() {
            attempt.await
        } else {
            tokio::time::timeout(PER_ADDRESS_CONNECT_TIMEOUT, attempt)
                .await
                .unwrap_or_else(|_| Err(io::ErrorKind::TimedOut.into()))
        };
        match outcome {
            Ok(stream) => return Ok(stream),
            Err(e) => last_error = e,
        }
    }
    Err(last_error)
}

async fn tunnel(tcp: TcpStream, url: &Url, proxy: &ProxyTarget) -> Result<TcpStream> {
    let authority = format!("{}:{}", bracketed(url.host()), url.port());
    let mut request = format!("CONNECT {authority} HTTP/1.1\r\nHost: {authority}\r\n");
    if let Some(credentials) = &proxy.authorization {
        request.push_str(&format!("Proxy-Authorization: {credentials}\r\n"));
    }
    request.push_str("\r\n");
    let mut conn = Conn::new(Io::Plain(tcp));
    conn.write_all(request.as_bytes())
        .await
        .map_err(Error::Connect)?;
    let head = conn
        .read_head(&Limits {
            read_timeout: None,
            deadline: None,
        })
        .await?;
    if !(200..300).contains(&head.status) {
        return Err(Error::Proxy(format!(
            "CONNECT to {authority} was refused with status {}",
            head.status
        )));
    }
    conn.into_tcp()
}

pub(crate) fn bracketed(host: &str) -> String {
    if host.contains(':') {
        format!("[{host}]")
    } else {
        host.to_string()
    }
}
