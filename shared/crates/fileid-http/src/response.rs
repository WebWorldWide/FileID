use crate::conn::{Abort, Conn, Limits};
use crate::error::{Error, Phase, Result};
use crate::head::{BodyFraming, ChunkDecoder, Head, Headers};
use crate::pool::{Key, Pool};
use std::io;
use std::sync::Arc;

const MAX_READ: u64 = 64 * 1024;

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
}

/// A response whose body is read incrementally with [`Response::chunk`] or [`Response::chunk_blocking`]. Dropping it before the body ends closes the connection.
pub struct Response {
    status: StatusCode,
    headers: Headers,
    content_length: Option<u64>,
    /// `None` after a [`Response::chunk`] future was dropped mid-read, which closes the connection.
    body: Option<Body>,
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
        };
        body.release_if_finished();
        Ok(Self {
            status: StatusCode(head.status),
            content_length: head.content_length()?,
            headers: head.headers,
            body: Some(body),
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

    /// The next piece of the body, or `None` once it has been read completely. Reads run on the blocking pool; dropping the future closes the connection and fails later reads.
    pub async fn chunk(&mut self) -> Result<Option<Vec<u8>>> {
        let mut body = self.body.take().ok_or_else(lost)?;
        if let Some(piece) = body.next_piece(false)? {
            self.body = Some(body);
            return Ok(piece);
        }
        let abort = Abort::default();
        if let Some(conn) = &body.conn {
            abort.arm(conn)?;
        }
        let on_drop = abort.on_drop();
        let read = fileid_rt::task::spawn_blocking(move || {
            let piece = body.next_piece(true);
            (body, piece)
        })
        .await;
        on_drop.disarm();
        let (body, piece) = read.map_err(|e| Error::Io(e.into()))?;
        self.body = Some(body);
        Ok(piece?.flatten())
    }

    /// The next piece of the body, read on this thread.
    pub fn chunk_blocking(&mut self) -> Result<Option<Vec<u8>>> {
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

fn lost() -> Error {
    Error::Io(io::Error::new(
        io::ErrorKind::ConnectionAborted,
        "an earlier body read was cancelled",
    ))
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
        if !matches!(self.state, BodyState::Finished) {
            return;
        }
        if let (Some(conn), Some(reuse)) = (self.conn.take(), self.reuse.take())
            && conn.buffered().is_empty()
        {
            reuse.pool.put(reuse.key, conn);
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
    let mut piece = Vec::with_capacity(capacity);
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
