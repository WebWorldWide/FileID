use crate::error::{Error, Phase, ProtocolError, Result};
use crate::head::{Head, MAX_INTERIM_RESPONSES, is_interim, parse_head};
use crate::proxy::ProxyTarget;
use crate::url::{Scheme, Url};
use rustls::{ClientConfig, ClientConnection, StreamOwned};
use std::io::{self, Read, Write};
use std::net::{IpAddr, Shutdown, SocketAddr, TcpStream, ToSocketAddrs};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const READ_RESERVE: usize = 32 * 1024;
/// rustls hands out at most one record's plaintext per read, and a TLS record carries at most 16 KiB.
const TLS_RECORD_PLAINTEXT: usize = 16 * 1024;
const PER_ADDRESS_CONNECT_TIMEOUT: Duration = Duration::from_secs(5);

/// Time limits for one request: each read or write may take at most `read_timeout`, and the whole request at most until `deadline`.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Limits {
    pub read_timeout: Option<Duration>,
    pub deadline: Option<Instant>,
}

impl Limits {
    /// Runs one socket operation with the socket's timeout set to what is left of the budget. A timeout comes back as [`Error::Timeout`] naming `phase`, or [`Phase::Total`] when the deadline was the tighter limit.
    pub fn run<T>(
        &self,
        conn: &mut Conn,
        phase: Phase,
        operation: impl FnOnce(&mut Conn) -> io::Result<T>,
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
        let timed_out = Error::Timeout(if limited_by_deadline {
            Phase::Total
        } else {
            phase
        });
        if budget.is_some_and(|b| b.is_zero()) {
            return Err(timed_out);
        }
        conn.set_timeout(phase, budget).map_err(Error::Io)?;
        match operation(conn) {
            Ok(value) => Ok(value),
            Err(e) if is_timeout(&e) => Err(timed_out),
            Err(e) => Err(Error::Io(e)),
        }
    }
}

fn is_timeout(error: &io::Error) -> bool {
    matches!(
        error.kind(),
        io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut
    )
}

/// The socket under a connection, shared so another thread can shut it down to end a blocked read or write.
#[derive(Debug, Clone)]
pub(crate) struct Sock(Arc<TcpStream>);

impl Read for Sock {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        (&*self.0).read(buf)
    }
}

impl Write for Sock {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        (&*self.0).write(buf)
    }

    fn flush(&mut self) -> io::Result<()> {
        (&*self.0).flush()
    }
}

/// Lets the async side of a request end its blocking half: firing shuts the armed socket down, so a read or write blocked on it returns at once, and refuses any socket armed later.
#[derive(Debug, Clone, Default)]
pub(crate) struct Abort(Arc<Mutex<AbortState>>);

#[derive(Debug, Default)]
struct AbortState {
    fired: bool,
    socket: Option<Sock>,
}

impl Abort {
    fn state(&self) -> std::sync::MutexGuard<'_, AbortState> {
        self.0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    pub fn arm(&self, conn: &Conn) -> Result<()> {
        let mut state = self.state();
        if state.fired {
            let _ = conn.sock.0.shutdown(Shutdown::Both);
            return Err(cancelled());
        }
        state.socket = Some(conn.sock.clone());
        Ok(())
    }

    pub fn fire(&self) {
        let mut state = self.state();
        state.fired = true;
        if let Some(socket) = state.socket.take() {
            let _ = socket.0.shutdown(Shutdown::Both);
        }
    }

    /// Fires when dropped unless [`AbortOnDrop::disarm`] ran first.
    pub fn on_drop(&self) -> AbortOnDrop {
        AbortOnDrop(Some(self.clone()))
    }
}

pub(crate) fn cancelled() -> Error {
    Error::Io(io::Error::new(
        io::ErrorKind::Interrupted,
        "request cancelled",
    ))
}

pub(crate) struct AbortOnDrop(Option<Abort>);

impl AbortOnDrop {
    pub fn disarm(mut self) {
        self.0 = None;
    }
}

impl Drop for AbortOnDrop {
    fn drop(&mut self) {
        if let Some(abort) = self.0.take() {
            abort.fire();
        }
    }
}

enum Io {
    Plain(Sock),
    Tls(Box<StreamOwned<ClientConnection, Sock>>),
}

impl Io {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        match self {
            Io::Plain(s) => s.read(buf),
            Io::Tls(s) => s.read(buf),
        }
    }

    fn write_all(&mut self, bytes: &[u8]) -> io::Result<()> {
        match self {
            Io::Plain(s) => s.write_all(bytes),
            Io::Tls(s) => s.write_all(bytes),
        }
    }

    fn flush(&mut self) -> io::Result<()> {
        match self {
            Io::Plain(s) => s.flush(),
            Io::Tls(s) => s.flush(),
        }
    }
}

/// A connection with a read buffer that holds bytes received but not yet consumed.
pub(crate) struct Conn {
    io: Io,
    sock: Sock,
    buf: Vec<u8>,
    start: usize,
    read_timeout: Option<Duration>,
    write_timeout: Option<Duration>,
}

impl Conn {
    fn new(io: Io, sock: Sock) -> Self {
        Self {
            io,
            sock,
            buf: Vec::new(),
            start: 0,
            read_timeout: None,
            write_timeout: None,
        }
    }

    fn set_timeout(&mut self, phase: Phase, timeout: Option<Duration>) -> io::Result<()> {
        if phase == Phase::Write {
            if self.write_timeout != timeout {
                self.sock.0.set_write_timeout(timeout)?;
                self.write_timeout = timeout;
            }
        } else if self.read_timeout != timeout {
            self.sock.0.set_read_timeout(timeout)?;
            self.read_timeout = timeout;
        }
        Ok(())
    }

    pub fn buffered(&self) -> &[u8] {
        &self.buf[self.start..]
    }

    pub fn consume(&mut self, n: usize) {
        self.start += n;
    }

    pub fn fill(&mut self) -> io::Result<usize> {
        if self.start == self.buf.len() {
            self.buf.clear();
            self.start = 0;
        } else if self.start >= READ_RESERVE {
            self.buf.drain(..self.start);
            self.start = 0;
        }
        let at_most = self.read_size(READ_RESERVE);
        read_appending(&mut self.io, &mut self.buf, at_most)
    }

    pub fn read_into(&mut self, out: &mut Vec<u8>, at_most: usize) -> io::Result<usize> {
        let at_most = self.read_size(at_most);
        read_appending(&mut self.io, out, at_most)
    }

    /// Over TLS one read never returns more than a record, so the room zero-filled for it is capped at one record.
    fn read_size(&self, at_most: usize) -> usize {
        match self.io {
            Io::Tls(_) => at_most.min(TLS_RECORD_PLAINTEXT),
            Io::Plain(_) => at_most,
        }
    }

    pub fn write_all(&mut self, bytes: &[u8]) -> io::Result<()> {
        self.io.write_all(bytes)
    }

    pub fn flush(&mut self) -> io::Result<()> {
        self.io.flush()
    }

    fn into_plain(self) -> Result<Sock> {
        match self.io {
            Io::Plain(sock) if self.buf.len() == self.start => Ok(sock),
            _ => Err(Error::Proxy(
                "proxy sent data after its CONNECT reply".into(),
            )),
        }
    }

    /// Reads one final response head, skipping interim (1xx) responses.
    pub fn read_head(&mut self, limits: &Limits) -> Result<Head> {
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
            if limits.run(self, Phase::Read, Conn::fill)? == 0 {
                return Err(if received {
                    Error::Io(io::ErrorKind::UnexpectedEof.into())
                } else {
                    ProtocolError::ConnectionClosed.into()
                });
            }
        }
    }
}

fn read_appending(io: &mut Io, out: &mut Vec<u8>, at_most: usize) -> io::Result<usize> {
    let len = out.len();
    out.resize(len + at_most, 0);
    let result = loop {
        match io.read(&mut out[len..]) {
            Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
            other => break other,
        }
    };
    out.truncate(len + *result.as_ref().unwrap_or(&0));
    result
}

/// Opens a connection to `url`, through `proxy` if given, with `timeout` bounding the name lookup, TCP connect, proxy tunnel and TLS handshake together, and the request's own `request_deadline` bounding them too. An `abort` that fires shuts the socket down and ends the attempt.
pub(crate) fn connect(
    url: &Url,
    proxy: Option<&ProxyTarget>,
    tls: &Arc<ClientConfig>,
    timeout: Duration,
    request_deadline: Option<Instant>,
    abort: Option<&Abort>,
) -> Result<Conn> {
    let own = Instant::now().checked_add(timeout);
    let request_is_tighter =
        request_deadline.is_some_and(|request| own.is_none_or(|own| request <= own));
    let deadline = if request_is_tighter {
        request_deadline
    } else {
        own
    };
    match open(url, proxy, tls, deadline, abort) {
        // Decided by which limit was set, not by the clock afterwards: Windows socket timeouts can fire a timer tick
        // before the deadline they were computed from.
        Err(Error::Timeout(Phase::Connect)) if request_is_tighter => {
            Err(Error::Timeout(Phase::Total))
        }
        other => other,
    }
}

fn open(
    url: &Url,
    proxy: Option<&ProxyTarget>,
    tls: &Arc<ClientConfig>,
    deadline: Option<Instant>,
    abort: Option<&Abort>,
) -> Result<Conn> {
    let (host, port) = proxy.map_or((url.host(), url.port()), |p| (p.host.as_str(), p.port));
    let addresses = resolve(host, port, deadline)?;
    let tcp = tcp_connect(&addresses, deadline)?;
    tcp.set_nodelay(true).map_err(Error::Connect)?;
    let sock = Sock(Arc::new(tcp));
    let conn = Conn::new(Io::Plain(sock.clone()), sock.clone());
    if let Some(abort) = abort {
        abort.arm(&conn)?;
    }
    let mut plain = match proxy {
        Some(proxy) if url.scheme() == Scheme::Https => tunnel(conn, url, proxy, deadline)?,
        _ => conn.into_plain()?,
    };
    if url.scheme() == Scheme::Https {
        let name = rustls_pki_types::ServerName::try_from(url.host().to_string())
            .map_err(|e| Error::InvalidUrl(format!("bad TLS server name: {e}")))?;
        let mut session = ClientConnection::new(tls.clone(), name)
            .map_err(|e| Error::Connect(io::Error::new(io::ErrorKind::InvalidData, e)))?;
        while session.is_handshaking() {
            set_both_timeouts(&sock, remaining(deadline)?).map_err(Error::Connect)?;
            match session.complete_io(&mut plain) {
                Ok((0, 0)) if session.is_handshaking() => {
                    return Err(Error::Connect(io::ErrorKind::UnexpectedEof.into()));
                }
                Ok(_) => {}
                Err(e) if is_timeout(&e) => return Err(Error::Timeout(Phase::Connect)),
                Err(e) => return Err(Error::Connect(e)),
            }
        }
        set_both_timeouts(&sock, None).map_err(Error::Connect)?;
        return Ok(Conn::new(
            Io::Tls(Box::new(StreamOwned::new(session, plain))),
            sock,
        ));
    }
    set_both_timeouts(&sock, None).map_err(Error::Connect)?;
    Ok(Conn::new(Io::Plain(plain), sock))
}

fn remaining(deadline: Option<Instant>) -> Result<Option<Duration>> {
    match deadline.map(|d| d.saturating_duration_since(Instant::now())) {
        Some(rest) if rest.is_zero() => Err(Error::Timeout(Phase::Connect)),
        other => Ok(other),
    }
}

fn set_both_timeouts(sock: &Sock, timeout: Option<Duration>) -> io::Result<()> {
    sock.0.set_read_timeout(timeout)?;
    sock.0.set_write_timeout(timeout)
}

/// Looks `host` up on a helper thread so the connect deadline also bounds the system resolver.
fn resolve(host: &str, port: u16, deadline: Option<Instant>) -> Result<Vec<SocketAddr>> {
    if let Ok(ip) = host.parse::<IpAddr>() {
        return Ok(vec![SocketAddr::new(ip, port)]);
    }
    let (tx, rx) = std::sync::mpsc::channel();
    let name = host.to_string();
    std::thread::Builder::new()
        .name("fileid-http-resolve".into())
        .spawn(move || {
            let _ = tx.send(
                (name.as_str(), port)
                    .to_socket_addrs()
                    .map(Iterator::collect::<Vec<_>>),
            );
        })
        .map_err(Error::Connect)?;
    let lookup_failed = || Error::Connect(io::Error::other("name lookup failed"));
    let outcome = match remaining(deadline)? {
        Some(rest) => rx.recv_timeout(rest).map_err(|e| match e {
            std::sync::mpsc::RecvTimeoutError::Timeout => Error::Timeout(Phase::Connect),
            std::sync::mpsc::RecvTimeoutError::Disconnected => lookup_failed(),
        })?,
        None => rx.recv().map_err(|_| lookup_failed())?,
    };
    outcome.map_err(Error::Connect)
}

fn tcp_connect(resolved: &[SocketAddr], deadline: Option<Instant>) -> Result<TcpStream> {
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
        let rest = remaining(deadline)?;
        let limit = if index + 1 == ordered.len() {
            rest
        } else {
            Some(rest.map_or(PER_ADDRESS_CONNECT_TIMEOUT, |r| {
                r.min(PER_ADDRESS_CONNECT_TIMEOUT)
            }))
        };
        let outcome = match limit {
            Some(limit) => TcpStream::connect_timeout(address, limit),
            None => TcpStream::connect(address),
        };
        match outcome {
            Ok(stream) => return Ok(stream),
            Err(e) => last_error = e,
        }
    }
    remaining(deadline)?;
    Err(Error::Connect(last_error))
}

fn tunnel(
    mut conn: Conn,
    url: &Url,
    proxy: &ProxyTarget,
    deadline: Option<Instant>,
) -> Result<Sock> {
    let limits = Limits {
        read_timeout: None,
        deadline,
    };
    let as_connect = |e: Error| match e {
        Error::Timeout(_) => Error::Timeout(Phase::Connect),
        Error::Io(e) => Error::Connect(e),
        other => other,
    };
    let authority = format!("{}:{}", bracketed(url.host()), url.port());
    let mut request = format!("CONNECT {authority} HTTP/1.1\r\nHost: {authority}\r\n");
    if let Some(credentials) = &proxy.authorization {
        request.push_str(&format!("Proxy-Authorization: {credentials}\r\n"));
    }
    request.push_str("\r\n");
    limits
        .run(&mut conn, Phase::Write, |c| c.write_all(request.as_bytes()))
        .map_err(as_connect)?;
    let head = conn.read_head(&limits).map_err(|e| match e {
        Error::Timeout(_) => Error::Timeout(Phase::Connect),
        other => other,
    })?;
    if !(200..300).contains(&head.status) {
        return Err(Error::Proxy(format!(
            "CONNECT to {authority} was refused with status {}",
            head.status
        )));
    }
    conn.into_plain()
}

pub(crate) fn bracketed(host: &str) -> String {
    if host.contains(':') {
        format!("[{host}]")
    } else {
        host.to_string()
    }
}
