//! Async read and write traits, buffered reading, and stdin.
//!
//! Without a reactor, stdin, files and child pipes do their reads and writes on the blocking pool through
//! [`Blocking`]: one operation in flight at a time, its result kept in the object so a dropped future loses nothing.

use crate::task::JoinHandle;
use std::future::Future;
use std::io::{self, Read, Write};
use std::pin::Pin;
use std::task::{Context, Poll, ready};

pub trait AsyncRead {
    fn poll_read(self: Pin<&mut Self>, cx: &mut Context<'_>, buf: &mut [u8]) -> Poll<io::Result<usize>>;
}

pub trait AsyncWrite {
    fn poll_write(self: Pin<&mut Self>, cx: &mut Context<'_>, buf: &[u8]) -> Poll<io::Result<usize>>;
    fn poll_flush(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>>;
    fn poll_shutdown(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>>;
}

/// A reader with an internal buffer: `poll_fill_buf` makes [`AsyncBufRead::buffer`] non-empty unless at end of input.
pub trait AsyncBufRead: AsyncRead {
    fn poll_fill_buf(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>>;
    fn buffer(&self) -> &[u8];
    fn consume(self: Pin<&mut Self>, amt: usize);
}

impl<T: AsyncRead + Unpin + ?Sized> AsyncRead for &mut T {
    fn poll_read(mut self: Pin<&mut Self>, cx: &mut Context<'_>, buf: &mut [u8]) -> Poll<io::Result<usize>> {
        Pin::new(&mut **self).poll_read(cx, buf)
    }
}

impl<T: AsyncRead + Unpin + ?Sized> AsyncRead for Box<T> {
    fn poll_read(mut self: Pin<&mut Self>, cx: &mut Context<'_>, buf: &mut [u8]) -> Poll<io::Result<usize>> {
        Pin::new(&mut **self).poll_read(cx, buf)
    }
}

impl<T: AsyncWrite + Unpin + ?Sized> AsyncWrite for &mut T {
    fn poll_write(mut self: Pin<&mut Self>, cx: &mut Context<'_>, buf: &[u8]) -> Poll<io::Result<usize>> {
        Pin::new(&mut **self).poll_write(cx, buf)
    }
    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut **self).poll_flush(cx)
    }
    fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut **self).poll_shutdown(cx)
    }
}

impl<T: AsyncWrite + Unpin + ?Sized> AsyncWrite for Box<T> {
    fn poll_write(mut self: Pin<&mut Self>, cx: &mut Context<'_>, buf: &[u8]) -> Poll<io::Result<usize>> {
        Pin::new(&mut **self).poll_write(cx, buf)
    }
    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut **self).poll_flush(cx)
    }
    fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut **self).poll_shutdown(cx)
    }
}

impl<T: AsyncBufRead + Unpin + ?Sized> AsyncBufRead for &mut T {
    fn poll_fill_buf(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut **self).poll_fill_buf(cx)
    }
    fn buffer(&self) -> &[u8] {
        (**self).buffer()
    }
    fn consume(mut self: Pin<&mut Self>, amt: usize) {
        Pin::new(&mut **self).consume(amt);
    }
}

impl AsyncRead for &[u8] {
    fn poll_read(mut self: Pin<&mut Self>, _: &mut Context<'_>, buf: &mut [u8]) -> Poll<io::Result<usize>> {
        Poll::Ready(Read::read(&mut *self, buf))
    }
}

impl AsyncWrite for Vec<u8> {
    fn poll_write(self: Pin<&mut Self>, _: &mut Context<'_>, buf: &[u8]) -> Poll<io::Result<usize>> {
        self.get_mut().extend_from_slice(buf);
        Poll::Ready(Ok(buf.len()))
    }
    fn poll_flush(self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<io::Result<()>> {
        Poll::Ready(Ok(()))
    }
    fn poll_shutdown(self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<io::Result<()>> {
        Poll::Ready(Ok(()))
    }
}

pub trait AsyncReadExt: AsyncRead {
    fn read<'a>(&'a mut self, buf: &'a mut [u8]) -> impl Future<Output = io::Result<usize>> + 'a
    where
        Self: Unpin,
    {
        std::future::poll_fn(move |cx| Pin::new(&mut *self).poll_read(cx, buf))
    }

    fn read_exact<'a>(&'a mut self, buf: &'a mut [u8]) -> impl Future<Output = io::Result<usize>> + 'a
    where
        Self: Unpin,
    {
        let mut filled = 0;
        std::future::poll_fn(move |cx| {
            while filled < buf.len() {
                let n = ready!(Pin::new(&mut *self).poll_read(cx, &mut buf[filled..]))?;
                if n == 0 {
                    return Poll::Ready(Err(io::ErrorKind::UnexpectedEof.into()));
                }
                filled += n;
            }
            Poll::Ready(Ok(filled))
        })
    }

    /// Appends everything up to end of input to `buf`; what was read stays in `buf` if the future is dropped.
    fn read_to_end<'a>(&'a mut self, buf: &'a mut Vec<u8>) -> impl Future<Output = io::Result<usize>> + 'a
    where
        Self: Unpin,
    {
        let start = buf.len();
        std::future::poll_fn(move |cx| {
            loop {
                if buf.capacity() - buf.len() < 4096 {
                    buf.reserve(8192.max(buf.len() - start));
                }
                let len = buf.len();
                buf.resize(buf.capacity(), 0);
                let result = Pin::new(&mut *self).poll_read(cx, &mut buf[len..]);
                match result {
                    Poll::Ready(Ok(0)) => {
                        buf.truncate(len);
                        return Poll::Ready(Ok(len - start));
                    }
                    Poll::Ready(Ok(n)) => buf.truncate(len + n),
                    Poll::Ready(Err(e)) => {
                        buf.truncate(len);
                        return Poll::Ready(Err(e));
                    }
                    Poll::Pending => {
                        buf.truncate(len);
                        return Poll::Pending;
                    }
                }
            }
        })
    }

    fn read_to_string<'a>(&'a mut self, out: &'a mut String) -> impl Future<Output = io::Result<usize>> + 'a
    where
        Self: Unpin,
    {
        async move {
            let mut bytes = Vec::new();
            let n = self.read_to_end(&mut bytes).await?;
            let text = String::from_utf8(bytes).map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
            out.push_str(&text);
            Ok(n)
        }
    }

    /// Reads at most `limit` bytes from this reader.
    fn take(self, limit: u64) -> Take<Self>
    where
        Self: Sized,
    {
        Take {
            inner: self,
            remaining: limit,
        }
    }
}

impl<R: AsyncRead + ?Sized> AsyncReadExt for R {}

pub struct Take<R> {
    inner: R,
    remaining: u64,
}

impl<R> Take<R> {
    pub fn limit(&self) -> u64 {
        self.remaining
    }

    pub fn into_inner(self) -> R {
        self.inner
    }
}

impl<R: AsyncRead + Unpin> AsyncRead for Take<R> {
    fn poll_read(mut self: Pin<&mut Self>, cx: &mut Context<'_>, buf: &mut [u8]) -> Poll<io::Result<usize>> {
        if self.remaining == 0 {
            return Poll::Ready(Ok(0));
        }
        let max = usize::try_from(self.remaining).unwrap_or(usize::MAX).min(buf.len());
        let n = ready!(Pin::new(&mut self.inner).poll_read(cx, &mut buf[..max]))?;
        self.remaining -= n as u64;
        Poll::Ready(Ok(n))
    }
}

pub trait AsyncWriteExt: AsyncWrite {
    fn write<'a>(&'a mut self, buf: &'a [u8]) -> impl Future<Output = io::Result<usize>> + 'a
    where
        Self: Unpin,
    {
        std::future::poll_fn(move |cx| Pin::new(&mut *self).poll_write(cx, buf))
    }

    fn write_all<'a>(&'a mut self, buf: &'a [u8]) -> impl Future<Output = io::Result<()>> + 'a
    where
        Self: Unpin,
    {
        let mut written = 0;
        std::future::poll_fn(move |cx| {
            while written < buf.len() {
                let n = ready!(Pin::new(&mut *self).poll_write(cx, &buf[written..]))?;
                if n == 0 {
                    return Poll::Ready(Err(io::ErrorKind::WriteZero.into()));
                }
                written += n;
            }
            Poll::Ready(Ok(()))
        })
    }

    fn flush(&mut self) -> impl Future<Output = io::Result<()>> + '_
    where
        Self: Unpin,
    {
        std::future::poll_fn(move |cx| Pin::new(&mut *self).poll_flush(cx))
    }

    fn shutdown(&mut self) -> impl Future<Output = io::Result<()>> + '_
    where
        Self: Unpin,
    {
        std::future::poll_fn(move |cx| Pin::new(&mut *self).poll_shutdown(cx))
    }
}

impl<W: AsyncWrite + ?Sized> AsyncWriteExt for W {}

/// Completes with the reader's buffered bytes, filling the buffer first if it is empty.
pub struct FillBuf<'a, R: ?Sized> {
    reader: Option<&'a mut R>,
}

impl<'a, R: AsyncBufRead + Unpin + ?Sized> Future for FillBuf<'a, R> {
    type Output = io::Result<&'a [u8]>;

    fn poll(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Self::Output> {
        let reader = self.reader.as_mut().expect("FillBuf polled after it completed");
        ready!(Pin::new(&mut **reader).poll_fill_buf(cx))?;
        let reader: &'a R = self.reader.take().expect("FillBuf holds its reader");
        Poll::Ready(Ok(reader.buffer()))
    }
}

pub trait AsyncBufReadExt: AsyncBufRead {
    fn fill_buf(&mut self) -> FillBuf<'_, Self>
    where
        Self: Unpin,
    {
        FillBuf { reader: Some(self) }
    }

    fn consume(&mut self, amt: usize)
    where
        Self: Unpin,
    {
        AsyncBufRead::consume(Pin::new(self), amt);
    }

    /// Appends bytes up to and including `byte` (or end of input) to `buf`.
    fn read_until<'a>(&'a mut self, byte: u8, buf: &'a mut Vec<u8>) -> impl Future<Output = io::Result<usize>> + 'a
    where
        Self: Unpin,
    {
        let mut read = 0;
        std::future::poll_fn(move |cx| poll_read_until(Pin::new(&mut *self), cx, byte, buf, &mut read))
    }

    /// Appends one line, with its newline, to `out`.
    fn read_line<'a>(&'a mut self, out: &'a mut String) -> impl Future<Output = io::Result<usize>> + 'a
    where
        Self: Unpin,
    {
        async move {
            let mut bytes = Vec::new();
            let n = self.read_until(b'\n', &mut bytes).await?;
            let text = String::from_utf8(bytes).map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
            out.push_str(&text);
            Ok(n)
        }
    }

    fn lines(self) -> Lines<Self>
    where
        Self: Sized,
    {
        Lines {
            reader: self,
            pending: Vec::new(),
        }
    }
}

impl<R: AsyncBufRead + ?Sized> AsyncBufReadExt for R {}

fn poll_read_until<R: AsyncBufRead + ?Sized>(
    mut reader: Pin<&mut R>,
    cx: &mut Context<'_>,
    byte: u8,
    out: &mut Vec<u8>,
    read: &mut usize,
) -> Poll<io::Result<usize>> {
    loop {
        ready!(reader.as_mut().poll_fill_buf(cx))?;
        let available = reader.buffer();
        let (done, used) = match available.iter().position(|&b| b == byte) {
            Some(i) => {
                out.extend_from_slice(&available[..=i]);
                (true, i + 1)
            }
            None => {
                out.extend_from_slice(available);
                (available.is_empty(), available.len())
            }
        };
        reader.as_mut().consume(used);
        *read += used;
        if done {
            return Poll::Ready(Ok(std::mem::take(read)));
        }
    }
}

/// Lines of a reader, without their line endings. Partial lines stay in the `Lines` if a `next_line` future is
/// dropped, so it is safe to use in `select!`.
pub struct Lines<R> {
    reader: R,
    pending: Vec<u8>,
}

impl<R: AsyncBufRead + Unpin> Lines<R> {
    pub async fn next_line(&mut self) -> io::Result<Option<String>> {
        std::future::poll_fn(|cx| self.poll_next_line(cx)).await
    }

    pub fn poll_next_line(&mut self, cx: &mut Context<'_>) -> Poll<io::Result<Option<String>>> {
        let mut read = 0;
        let n = ready!(poll_read_until(
            Pin::new(&mut self.reader),
            cx,
            b'\n',
            &mut self.pending,
            &mut read
        ))?;
        if n == 0 && self.pending.is_empty() {
            return Poll::Ready(Ok(None));
        }
        let mut bytes = std::mem::take(&mut self.pending);
        if bytes.last() == Some(&b'\n') {
            bytes.pop();
            if bytes.last() == Some(&b'\r') {
                bytes.pop();
            }
        }
        match String::from_utf8(bytes) {
            Ok(line) => Poll::Ready(Ok(Some(line))),
            Err(e) => Poll::Ready(Err(io::Error::new(io::ErrorKind::InvalidData, e))),
        }
    }

    pub fn get_mut(&mut self) -> &mut R {
        &mut self.reader
    }

    pub fn into_inner(self) -> R {
        self.reader
    }
}

const DEFAULT_BUF_SIZE: usize = 8 * 1024;

pub struct BufReader<R> {
    inner: R,
    buf: Box<[u8]>,
    pos: usize,
    cap: usize,
}

impl<R: AsyncRead> BufReader<R> {
    pub fn new(inner: R) -> Self {
        Self::with_capacity(DEFAULT_BUF_SIZE, inner)
    }

    pub fn with_capacity(capacity: usize, inner: R) -> Self {
        Self {
            inner,
            buf: vec![0; capacity.max(1)].into_boxed_slice(),
            pos: 0,
            cap: 0,
        }
    }

    pub fn get_ref(&self) -> &R {
        &self.inner
    }

    pub fn get_mut(&mut self) -> &mut R {
        &mut self.inner
    }

    pub fn into_inner(self) -> R {
        self.inner
    }
}

impl<R: AsyncRead + Unpin> AsyncRead for BufReader<R> {
    fn poll_read(mut self: Pin<&mut Self>, cx: &mut Context<'_>, out: &mut [u8]) -> Poll<io::Result<usize>> {
        if self.pos == self.cap && out.len() >= self.buf.len() {
            return Pin::new(&mut self.inner).poll_read(cx, out);
        }
        ready!(self.as_mut().poll_fill_buf(cx))?;
        let available = self.buffer();
        let n = available.len().min(out.len());
        out[..n].copy_from_slice(&available[..n]);
        AsyncBufRead::consume(self, n);
        Poll::Ready(Ok(n))
    }
}

impl<R: AsyncRead + Unpin> AsyncBufRead for BufReader<R> {
    fn poll_fill_buf(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        let this = self.get_mut();
        if this.pos >= this.cap {
            let n = ready!(Pin::new(&mut this.inner).poll_read(cx, &mut this.buf))?;
            this.pos = 0;
            this.cap = n;
        }
        Poll::Ready(Ok(()))
    }

    fn buffer(&self) -> &[u8] {
        &self.buf[self.pos..self.cap]
    }

    fn consume(self: Pin<&mut Self>, amt: usize) {
        let this = self.get_mut();
        this.pos = (this.pos + amt).min(this.cap);
    }
}

/// The most one blocking-pool read or write moves at a time.
const MAX_CHUNK: usize = 2 * 1024 * 1024;

enum Op<T> {
    Idle(Option<T>),
    Reading(JoinHandle<(T, Vec<u8>, io::Result<usize>)>),
    Writing(JoinHandle<(T, Vec<u8>, io::Result<()>)>),
}

/// Runs a blocking reader or writer's operations on the blocking pool, one at a time. Writes are queued: a write
/// completes once its bytes are copied, and its error, if any, surfaces from the next operation or from flush.
pub struct Blocking<T> {
    op: Op<T>,
    read_buf: Vec<u8>,
    read_pos: usize,
    spare: Vec<u8>,
    write_error: Option<io::Error>,
}

impl<T> Unpin for Blocking<T> {}

impl<T> std::fmt::Debug for Blocking<T> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Blocking")
            .field("buffered", &self.buffered())
            .finish_non_exhaustive()
    }
}

impl<T> Blocking<T> {
    pub fn new(inner: T) -> Self {
        Self {
            op: Op::Idle(Some(inner)),
            read_buf: Vec::new(),
            read_pos: 0,
            spare: Vec::new(),
            write_error: None,
        }
    }

    /// The wrapped value, once no operation is in flight.
    pub fn get_mut(&mut self) -> Option<&mut T> {
        match &mut self.op {
            Op::Idle(inner) => inner.as_mut(),
            _ => None,
        }
    }

    /// Bytes read ahead and not yet handed out.
    pub fn buffered(&self) -> usize {
        self.read_buf.len() - self.read_pos
    }
}

impl<T: Send + 'static> Blocking<T> {
    fn poll_idle(&mut self, cx: &mut Context<'_>) -> Poll<io::Result<T>> {
        loop {
            match &mut self.op {
                Op::Idle(inner) => {
                    return Poll::Ready(
                        inner
                            .take()
                            .ok_or_else(|| io::Error::other("I/O object lost by a panic")),
                    );
                }
                Op::Reading(handle) => {
                    let (inner, buf, result) = ready!(Pin::new(handle).poll(cx)).map_err(io::Error::from)?;
                    self.op = Op::Idle(Some(inner));
                    self.read_buf = buf;
                    self.read_pos = 0;
                    match result {
                        Ok(n) => self.read_buf.truncate(n),
                        Err(e) => {
                            self.read_buf.clear();
                            return Poll::Ready(Err(e));
                        }
                    }
                }
                Op::Writing(handle) => {
                    let (inner, buf, result) = ready!(Pin::new(handle).poll(cx)).map_err(io::Error::from)?;
                    self.op = Op::Idle(Some(inner));
                    self.spare = buf;
                    if let Err(e) = result {
                        self.write_error = Some(e);
                    }
                }
            }
        }
    }

    fn take_write_error(&mut self) -> io::Result<()> {
        self.write_error.take().map_or(Ok(()), Err)
    }
}

impl<T: Read + Send + 'static> AsyncRead for Blocking<T> {
    fn poll_read(mut self: Pin<&mut Self>, cx: &mut Context<'_>, out: &mut [u8]) -> Poll<io::Result<usize>> {
        let this = &mut *self;
        loop {
            if this.read_pos < this.read_buf.len() {
                let available = &this.read_buf[this.read_pos..];
                let n = available.len().min(out.len());
                out[..n].copy_from_slice(&available[..n]);
                this.read_pos += n;
                return Poll::Ready(Ok(n));
            }
            let was_reading = matches!(this.op, Op::Reading(_));
            let mut inner = ready!(this.poll_idle(cx))?;
            if let Err(e) = this.take_write_error() {
                this.op = Op::Idle(Some(inner));
                return Poll::Ready(Err(e));
            }
            if was_reading {
                this.op = Op::Idle(Some(inner));
                if this.read_pos == this.read_buf.len() {
                    return Poll::Ready(Ok(0));
                }
                continue;
            }
            if out.is_empty() {
                this.op = Op::Idle(Some(inner));
                return Poll::Ready(Ok(0));
            }
            let mut buf = std::mem::take(&mut this.read_buf);
            buf.clear();
            buf.resize(out.len().min(MAX_CHUNK), 0);
            this.read_pos = 0;
            this.op = Op::Reading(crate::task::spawn_blocking(move || {
                let result = loop {
                    match inner.read(&mut buf) {
                        Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
                        other => break other,
                    }
                };
                (inner, buf, result)
            }));
        }
    }
}

impl<T: Write + Send + 'static> AsyncWrite for Blocking<T> {
    fn poll_write(mut self: Pin<&mut Self>, cx: &mut Context<'_>, src: &[u8]) -> Poll<io::Result<usize>> {
        let this = &mut *self;
        let inner = ready!(this.poll_idle(cx))?;
        if let Err(e) = this.take_write_error() {
            this.op = Op::Idle(Some(inner));
            return Poll::Ready(Err(e));
        }
        let n = src.len().min(MAX_CHUNK);
        let mut buf = std::mem::take(&mut this.spare);
        buf.clear();
        buf.extend_from_slice(&src[..n]);
        this.op = Op::Writing(crate::task::spawn_blocking(move || {
            let mut inner = inner;
            let result = inner.write_all(&buf);
            (inner, buf, result)
        }));
        Poll::Ready(Ok(n))
    }

    /// Waits for the queued write; the wrapped writers (files, pipes) keep no buffer of their own to flush.
    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        let this = &mut *self;
        let inner = ready!(this.poll_idle(cx))?;
        this.op = Op::Idle(Some(inner));
        Poll::Ready(this.take_write_error())
    }

    fn poll_shutdown(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        self.poll_flush(cx)
    }
}

/// The process's standard input, read on the blocking pool.
pub struct Stdin {
    inner: Blocking<io::Stdin>,
}

pub fn stdin() -> Stdin {
    Stdin {
        inner: Blocking::new(io::stdin()),
    }
}

impl AsyncRead for Stdin {
    fn poll_read(mut self: Pin<&mut Self>, cx: &mut Context<'_>, buf: &mut [u8]) -> Poll<io::Result<usize>> {
        Pin::new(&mut self.inner).poll_read(cx, buf)
    }
}

/// Copies `reader` into `writer` until end of input; returns the bytes copied.
pub async fn copy<R, W>(reader: &mut R, writer: &mut W) -> io::Result<u64>
where
    R: AsyncRead + Unpin + ?Sized,
    W: AsyncWrite + Unpin + ?Sized,
{
    let mut buf = vec![0u8; 64 * 1024];
    let mut total = 0u64;
    loop {
        let n = reader.read(&mut buf).await?;
        if n == 0 {
            writer.flush().await?;
            return Ok(total);
        }
        writer.write_all(&buf[..n]).await?;
        total += n as u64;
    }
}
