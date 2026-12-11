use crate::conn::{Abort, Conn, Limits};
use crate::error::{Error, Phase, Result};
use crate::head::{BodyFraming, ChunkDecoder, Head, Headers};
use crate::pool::{Key, Pool};
use std::io;
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::task::{Context, Poll, Waker};

const MAX_READ: u64 = 64 * 1024;
/// How far the read-ahead thread behind [`Response::chunk`] may run ahead of the caller.
const READ_AHEAD: usize = 256 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct StatusCode(u16);

impl StatusCode {
    pub fn as_u16(self) -> u16 {
        self.0
    }

    pub fn is_success(self) -> bool {
        (200..300).contains(&self.0)
    }

    pub fn is_redirection(self) -> bool {
        (300..400).contains(&self.0)
    }

    pub fn is_client_error(self) -> bool {
        (400..500).contains(&self.0)
    }

    pub fn is_server_error(self) -> bool {
        (500..600).contains(&self.0)
    }
}

impl std::fmt::Display for StatusCode {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.0.fmt(f)
    }
}

enum BodyState {
    Finished,
    Length(u64),
    Chunked(ChunkDecoder),
    UntilClose,
}

pub(crate) struct Reuse {
    pub pool: Arc<Pool>,
    pub key: Key,
}

/// The unread rest of a body and the connection it arrives on.
struct Body {
    conn: Option<Conn>,
    state: BodyState,
    limits: Limits,
    reuse: Option<Reuse>,
    /// Set while a read-ahead thread owns the body: a finished connection then waits for [`Body::release`] instead of going back to the pool at once.
    hold_finished: bool,
}

/// A response whose body is read incrementally with [`Response::chunk`] or [`Response::chunk_blocking`]. Dropping it before the body ends closes the connection.
pub struct Response {
    status: StatusCode,
    headers: Headers,
    content_length: Option<u64>,
    /// `None` once a read-ahead thread owns the body.
    body: Option<Body>,
    read_ahead: Option<ReadAhead>,
}

impl Response {
    pub(crate) fn new(
        head: Head,
        request_was_head: bool,
        conn: Conn,
        limits: Limits,
        reuse: Option<Reuse>,
    ) -> Result<Self> {
        let framing = head.framing(request_was_head)?;
        let keep_alive = head.keeps_connection_alive() && framing != BodyFraming::UntilClose;
        let state = match framing {
            BodyFraming::None | BodyFraming::Length(0) => BodyState::Finished,
            BodyFraming::Length(n) => BodyState::Length(n),
            BodyFraming::Chunked => BodyState::Chunked(ChunkDecoder::new()),
            BodyFraming::UntilClose => BodyState::UntilClose,
        };
        let mut body = Body {
            conn: Some(conn),
            state,
            limits,
            reuse: reuse.filter(|_| keep_alive),
            hold_finished: false,
        };
        body.release_if_finished();
        Ok(Self {
            status: StatusCode(head.status),
            content_length: head.content_length()?,
            headers: head.headers,
            body: Some(body),
            read_ahead: None,
        })
    }

    pub fn status(&self) -> StatusCode {
        self.status
    }

    pub fn headers(&self) -> &Headers {
        &self.headers
    }

    /// The `Content-Length` header as a number. On a HEAD response this is the size of the resource, not of a body.
    pub fn content_length(&self) -> Option<u64> {
        self.content_length
    }

    /// The next piece of the body, or `None` once it has been read completely. The body is read on one blocking-pool thread that runs up to 256 KiB ahead, so a piece holds whatever arrived since the last call. Dropping the future loses nothing; dropping the response closes the connection.
    pub async fn chunk(&mut self) -> Result<Option<Vec<u8>>> {
        if let Some(body) = self.body.as_mut()
            && let Some(piece) = body.next_piece(false)?
        {
            return Ok(piece);
        }
        let read_ahead = match &mut self.read_ahead {
            Some(read_ahead) => read_ahead,
            None => {
                let body = self.body.take().ok_or_else(lost)?;
                self.read_ahead.insert(ReadAhead::start(body)?)
            }
        };
        std::future::poll_fn(|cx| read_ahead.poll_piece(Some(cx))).await
    }

    /// The next piece of the body, read on this thread.
    pub fn chunk_blocking(&mut self) -> Result<Option<Vec<u8>>> {
        if let Some(read_ahead) = &self.read_ahead {
            return read_ahead.wait_piece();
        }
        let body = self.body.as_mut().ok_or_else(lost)?;
        Ok(body.next_piece(true)?.flatten())
    }

    /// Reads and discards the body when it is no longer than `limit`, so the connection can be reused; otherwise drops it.
    pub(crate) fn discard(mut self, limit: u64) {
        let mut seen = 0u64;
        while let Ok(Some(piece)) = self.chunk_blocking() {
            seen += piece.len() as u64;
            if seen > limit {
                return;
            }
        }
    }
}

fn stopped(why: &'static str) -> Error {
    Error::Io(io::Error::new(io::ErrorKind::ConnectionAborted, why))
}

fn lost() -> Error {
    stopped("the body is no longer readable")
}

impl Body {
    /// The next piece, or `Ok(None)` when it needs socket I/O and `io` is false.
    fn next_piece(&mut self, io: bool) -> Result<Option<Option<Vec<u8>>>> {
        let Some(conn) = self.conn.as_mut() else {
            return Ok(Some(None));
        };
        let mut finished = false;
        let piece = match &mut self.state {
            BodyState::Finished => None,
            BodyState::Length(remaining) => {
                if !io && conn.buffered().is_empty() {
                    return Ok(None);
                }
                let piece = read_exact_part(conn, *remaining, &self.limits)?;
                *remaining -= piece.len() as u64;
                finished = *remaining == 0;
                Some(piece)
            }
            BodyState::Chunked(decoder) => loop {
                if conn.buffered().is_empty() {
                    if !io {
                        return Ok(None);
                    }
                    if self.limits.run(conn, Phase::Read, Conn::fill)? == 0 {
                        return Err(Error::Io(io::ErrorKind::UnexpectedEof.into()));
                    }
                }
                let mut out = Vec::new();
                let used = decoder.decode(conn.buffered(), &mut out)?;
                conn.consume(used);
                finished = decoder.is_done();
                if !out.is_empty() || finished {
                    break (!out.is_empty()).then_some(out);
                }
            },
            BodyState::UntilClose => {
                if !io && conn.buffered().is_empty() {
                    return Ok(None);
                }
                match read_exact_part(conn, MAX_READ, &self.limits) {
                    Ok(piece) => Some(piece),
                    Err(Error::Io(e)) if e.kind() == io::ErrorKind::UnexpectedEof => {
                        finished = true;
                        None
                    }
                    Err(e) => return Err(e),
                }
            }
        };
        if finished {
            self.state = BodyState::Finished;
        }
        self.release_if_finished();
        Ok(Some(piece))
    }

    fn release_if_finished(&mut self) {
        if !matches!(self.state, BodyState::Finished) || self.hold_finished {
            return;
        }
        self.release();
    }

    fn release(&mut self) {
        if let (Some(conn), Some(reuse)) = (self.conn.take(), self.reuse.take())
            && conn.buffered().is_empty()
        {
            reuse.pool.put(reuse.key, conn);
        }
    }
}

/// The hand-off between a read-ahead thread and the response that owns it.
struct ReadAhead {
    shared: Arc<Shared>,
}

struct Shared {
    state: Mutex<Pipe>,
    /// Signalled when the reader may continue: the caller took the buffered bytes or went away.
    room: Condvar,
    /// Signalled when bytes or the end arrive, for [`Response::chunk_blocking`].
    ready: Condvar,
}

#[derive(Default)]
struct Pipe {
    bytes: Vec<u8>,
    end: End,
    waker: Option<Waker>,
    /// Shuts the socket down to end a blocked read; dropped once the body ends so it no longer holds the socket open.
    abort: Option<Abort>,
    reader_waiting: bool,
    caller_blocked: bool,
    caller_gone: bool,
}

#[derive(Default)]
enum End {
    #[default]
    Running,
    Finished,
    Failed(Error),
    Reported,
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, Pipe> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Records the end of the body unless one is already recorded, and wakes the caller.
    fn end(&self, end: End) {
        let mut pipe = self.lock();
        if matches!(pipe.end, End::Running) {
            pipe.end = end;
            pipe.abort = None;
        }
        self.wake(pipe);
    }

    fn wake(&self, mut pipe: MutexGuard<'_, Pipe>) {
        let waker = pipe.waker.take();
        let blocked = pipe.caller_blocked;
        drop(pipe);
        if blocked {
            self.ready.notify_one();
        }
        if let Some(waker) = waker {
            waker.wake();
        }
    }
}

impl ReadAhead {
    fn start(mut body: Body) -> Result<Self> {
        let abort = Abort::default();
        if let Some(conn) = &body.conn {
            abort.arm(conn)?;
        }
        body.hold_finished = true;
        let shared = Arc::new(Shared {
            state: Mutex::new(Pipe {
                abort: Some(abort),
                ..Pipe::default()
            }),
            room: Condvar::new(),
            ready: Condvar::new(),
        });
        let reader = shared.clone();
        drop(fileid_rt::task::spawn_blocking(move || {
            read_ahead(body, &reader)
        }));
        Ok(Self { shared })
    }

    fn poll_piece(&self, cx: Option<&mut Context<'_>>) -> Poll<Result<Option<Vec<u8>>>> {
        let mut pipe = self.shared.lock();
        if !pipe.bytes.is_empty() {
            let bytes = std::mem::take(&mut pipe.bytes);
            let reader_waiting = pipe.reader_waiting;
            drop(pipe);
            if reader_waiting {
                self.shared.room.notify_one();
            }
            return Poll::Ready(Ok(Some(bytes)));
        }
        match std::mem::replace(&mut pipe.end, End::Reported) {
            End::Finished => {
                pipe.end = End::Finished;
                Poll::Ready(Ok(None))
            }
            End::Failed(error) => Poll::Ready(Err(error)),
            End::Reported => Poll::Ready(Err(stopped("the body already failed"))),
            End::Running => {
                pipe.end = End::Running;
                if let Some(cx) = cx
                    && !pipe.waker.as_ref().is_some_and(|w| w.will_wake(cx.waker()))
                {
                    pipe.waker = Some(cx.waker().clone());
                }
                Poll::Pending
            }
        }
    }

    fn wait_piece(&self) -> Result<Option<Vec<u8>>> {
        loop {
            if let Poll::Ready(piece) = self.poll_piece(None) {
                return piece;
            }
            let mut pipe = self.shared.lock();
            while pipe.bytes.is_empty() && matches!(pipe.end, End::Running) {
                pipe.caller_blocked = true;
                pipe = self
                    .shared
                    .ready
                    .wait(pipe)
                    .unwrap_or_else(PoisonError::into_inner);
            }
            pipe.caller_blocked = false;
        }
    }
}

impl Drop for ReadAhead {
    fn drop(&mut self) {
        let mut pipe = self.shared.lock();
        pipe.caller_gone = true;
        let abort = pipe.abort.take();
        drop(pipe);
        self.shared.room.notify_one();
        if let Some(abort) = abort {
            abort.fire();
        }
    }
}

/// Reads `body` into `shared` until it ends, fails or the caller goes away. A finished connection goes back to the pool only if the caller was still there once the abort was disarmed, so a dropped response can never shut down a pooled socket. It goes back before the end is reported, so a request sent right after the last piece finds it in the pool.
fn read_ahead(mut body: Body, shared: &Shared) {
    struct EndOnExit<'a>(&'a Shared);
    impl Drop for EndOnExit<'_> {
        fn drop(&mut self) {
            self.0.end(End::Failed(stopped("the body reader stopped")));
        }
    }
    let _end_on_exit = EndOnExit(shared);
    loop {
        let mut pipe = shared.lock();
        while pipe.bytes.len() >= READ_AHEAD && !pipe.caller_gone {
            pipe.reader_waiting = true;
            pipe = shared
                .room
                .wait(pipe)
                .unwrap_or_else(PoisonError::into_inner);
        }
        pipe.reader_waiting = false;
        if pipe.caller_gone {
            return;
        }
        drop(pipe);
        let piece = body.next_piece(true);
        let mut pipe = shared.lock();
        match piece {
            Ok(Some(Some(piece))) => {
                if pipe.bytes.is_empty() {
                    pipe.bytes = piece;
                } else {
                    pipe.bytes.extend_from_slice(&piece);
                }
                shared.wake(pipe);
            }
            Ok(_) => {
                let caller_gone = pipe.caller_gone;
                pipe.abort = None;
                if !caller_gone {
                    drop(pipe);
                    body.release();
                    pipe = shared.lock();
                }
                pipe.end = End::Finished;
                shared.wake(pipe);
                return;
            }
            Err(error) => {
                pipe.end = End::Failed(error);
                pipe.abort = None;
                shared.wake(pipe);
                return;
            }
        }
    }
}

fn read_exact_part(conn: &mut Conn, remaining: u64, limits: &Limits) -> Result<Vec<u8>> {
    if !conn.buffered().is_empty() {
        let take = conn
            .buffered()
            .len()
            .min(usize::try_from(remaining).unwrap_or(usize::MAX));
        let piece = conn.buffered()[..take].to_vec();
        conn.consume(take);
        return Ok(piece);
    }
    let capacity = usize::try_from(remaining.min(MAX_READ)).unwrap_or(0);
    let mut piece = Vec::new();
    if limits.run(conn, Phase::Read, |c| c.read_into(&mut piece, capacity))? == 0 {
        return Err(Error::Io(io::ErrorKind::UnexpectedEof.into()));
    }
    Ok(piece)
}

impl std::fmt::Debug for Response {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Response")
            .field("status", &self.status)
            .field("content_length", &self.content_length)
            .finish_non_exhaustive()
    }
}
