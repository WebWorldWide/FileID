//! A small HTTP/1.1 client over rustls.
//!
//! It exists for two jobs: user-initiated model downloads from an allowlisted set of hosts, and calls to a runtime on the loopback interface. It speaks HTTP/1.1 only, parses responses strictly, never pipelines, and follows redirects only where the caller's policy says so.

#![forbid(unsafe_code)]

mod client;
mod conn;
mod error;
mod head;
mod pool;
mod proxy;
mod response;
mod tls;
mod url;

#[cfg(any(test, feature = "test-server"))]
pub mod testing;

#[cfg(test)]
mod integration_tests;

pub use client::{Client, ClientBuilder, Method, RedirectPolicy, RequestBuilder};
pub use error::{Error, Phase, ProtocolError, Result};
pub use head::{BodyFraming, ChunkDecoder, Head, Headers, MAX_HEAD_BYTES, MAX_HEADERS, parse_head};
pub use proxy::ProxyConfig;
pub use response::{Response, StatusCode};
pub use tls::TrustRoots;
pub use url::{Scheme, Url};
