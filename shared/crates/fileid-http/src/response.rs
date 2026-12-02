use crate::conn::{Conn, Limits};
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

/// A response whose body is read incrementally with [`Response::chunk`]. Dropping it before the body ends closes the connection.
pub struct Response {
    status: StatusCode,
    headers: Headers,
    content_length: Option<u64>,
    conn: Option<Conn>,
    state: BodyState,
    limits: Limits,
    reuse: Option<Reuse>,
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
        let mut response = Self {
            status: StatusCode(head.status),
            content_length: head.content_length()?,
            headers: head.headers,
            conn: Some(conn),
            state,
            limits,
            reuse: reuse.filter(|_| keep_alive),
        };
        response.release_if_finished();
        Ok(response)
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

    /// The next piece of the body, or `None` once it has been read completely.
    pub async fn chunk(&mut self) -> Result<Option<Vec<u8>>> {
        let Some(conn) = self.conn.as_mut() else {
            return Ok(None);
        };
        let mut finished = false;
        let piece = match &mut self.state {
            BodyState::Finished => None,
            BodyState::Length(remaining) => {
                let piece = read_exact_part(conn, *remaining, &self.limits).await?;
                *remaining -= piece.len() as u64;
                finished = *remaining == 0;
                Some(piece)
            }
            BodyState::Chunked(decoder) => loop {
                if conn.buffered().is_empty()
                    && self.limits.run(Phase::Read, conn.fill()).await? == 0
                {
                    return Err(Error::Io(io::ErrorKind::UnexpectedEof.into()));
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
                let piece = read_exact_part(conn, MAX_READ, &self.limits).await;
                match piece {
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
        Ok(piece)
    }

    /// Reads and discards the body when it is no longer than `limit`, so the connection can be reused; otherwise drops it.
    pub(crate) async fn discard(mut self, limit: u64) {
        let mut seen = 0u64;
        while let Ok(Some(piece)) = self.chunk().await {
            seen += piece.len() as u64;
            if seen > limit {
                return;
            }
        }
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

async fn read_exact_part(conn: &mut Conn, remaining: u64, limits: &Limits) -> Result<Vec<u8>> {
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
    if limits
        .run(Phase::Read, conn.read_into(&mut piece, capacity))
        .await?
        == 0
    {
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
