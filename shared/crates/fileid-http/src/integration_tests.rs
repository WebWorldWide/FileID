use crate::testing::{Reply, TEST_CA_PEM, TestServer, file_handler};
use crate::{
    Client, ClientBuilder, Error, ProtocolError, ProxyConfig, RedirectPolicy, TrustRoots, Url,
};
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Duration;

const AMAZON_ROOT_PEM: &[u8] =
    include_bytes!("../../../security/pinned-roots/amazon-root-ca-1.pem");

fn trusting_test_ca() -> ClientBuilder {
    Client::builder()
        .no_proxy()
        .trust_roots(TrustRoots::from_pem([TEST_CA_PEM]).unwrap())
}

fn sample(len: usize) -> Arc<Vec<u8>> {
    Arc::new(
        (0..len)
            .map(|i| (i.wrapping_mul(31) ^ (i >> 7)) as u8)
            .collect(),
    )
}

async fn read_all(mut response: crate::Response) -> Result<Vec<u8>, Error> {
    let mut body = Vec::new();
    while let Some(piece) = response.chunk().await? {
        body.extend_from_slice(&piece);
    }
    Ok(body)
}

#[fileid_rt::test]
async fn https_get_returns_status_headers_and_body() {
    let server = TestServer::https(|_| Reply::new(200, "hello").header("X-Test", "yes")).await;
    let client = trusting_test_ca().build().unwrap();
    let response = client.get(&server.url("/x")).send().await.unwrap();
    assert!(response.status().is_success());
    assert_eq!(response.headers().get("x-test"), Some("yes"));
    assert_eq!(response.content_length(), Some(5));
    assert_eq!(read_all(response).await.unwrap(), b"hello");
}

#[fileid_rt::test]
async fn sequential_requests_share_one_connection() {
    let server = TestServer::https(|_| Reply::new(200, "ok")).await;
    let client = trusting_test_ca().build().unwrap();
    for _ in 0..4 {
        read_all(client.get(&server.url("/")).send().await.unwrap())
            .await
            .unwrap();
    }
    assert_eq!(server.stats.connections.load(Ordering::SeqCst), 1);
    assert_eq!(server.stats.requests.load(Ordering::SeqCst), 4);
}

/// A body too large for the first read goes through the read-ahead thread, which must put the connection back in the
/// pool before it reports the end; otherwise the next request can find the pool empty and open a second connection.
#[fileid_rt::test]
async fn sequential_read_ahead_bodies_share_one_connection() {
    let data = sample(1 << 20);
    let server = TestServer::https(file_handler(data.clone())).await;
    let client = trusting_test_ca().build().unwrap();
    for _ in 0..32 {
        let body = read_all(client.get(&server.url("/")).send().await.unwrap())
            .await
            .unwrap();
        assert_eq!(body.len(), data.len());
    }
    assert_eq!(server.stats.connections.load(Ordering::SeqCst), 1);
}

#[fileid_rt::test]
async fn a_connection_closed_by_the_server_is_not_reused() {
    let server = TestServer::https(|_| Reply::new(200, "ok").closing()).await;
    let client = trusting_test_ca().build().unwrap();
    for _ in 0..3 {
        read_all(client.get(&server.url("/")).send().await.unwrap())
            .await
            .unwrap();
    }
    assert_eq!(server.stats.connections.load(Ordering::SeqCst), 3);
}

#[fileid_rt::test]
async fn a_stale_pooled_connection_is_replaced_transparently() {
    let server = TestServer::https(|_| Reply::new(200, "ok").silently_closing()).await;
    let client = trusting_test_ca().build().unwrap();
    for _ in 0..3 {
        let response = client.get(&server.url("/")).send().await.unwrap();
        assert_eq!(read_all(response).await.unwrap(), b"ok");
        fileid_rt::time::sleep(Duration::from_millis(30)).await;
    }
    assert_eq!(server.stats.connections.load(Ordering::SeqCst), 3);
}

#[fileid_rt::test]
async fn pooling_can_be_disabled() {
    let server = TestServer::http(|_| Reply::new(200, "ok")).await;
    let client = Client::builder()
        .no_proxy()
        .pool_max_idle_per_host(0)
        .build()
        .unwrap();
    for _ in 0..2 {
        read_all(client.get(&server.url("/")).send().await.unwrap())
            .await
            .unwrap();
    }
    assert_eq!(server.stats.connections.load(Ordering::SeqCst), 2);
}

#[fileid_rt::test]
async fn a_body_dropped_early_does_not_poison_the_next_request() {
    let data = sample(2_000_000);
    let server = TestServer::https(file_handler(data.clone())).await;
    let client = trusting_test_ca().build().unwrap();
    let mut first = client.get(&server.url("/f")).send().await.unwrap();
    first.chunk().await.unwrap();
    drop(first);
    let second = client
        .get(&server.url("/f"))
        .header("Range", "bytes=10-19")
        .send()
        .await
        .unwrap();
    assert_eq!(read_all(second).await.unwrap(), &data[10..20]);
}

#[fileid_rt::test]
async fn a_body_read_ahead_returns_its_connection_to_the_pool() {
    let data = sample(1_500_000);
    let server = TestServer::https(file_handler(data.clone())).await;
    let client = trusting_test_ca().build().unwrap();
    for _ in 0..2 {
        let response = client.get(&server.url("/f")).send().await.unwrap();
        assert_eq!(read_all(response).await.unwrap(), *data);
    }
    assert_eq!(server.stats.connections.load(Ordering::SeqCst), 1);
}

#[fileid_rt::test]
async fn a_dropped_chunk_future_loses_no_bytes() {
    let data = sample(2_000_000);
    let server = TestServer::https(file_handler(data.clone())).await;
    let client = trusting_test_ca().build().unwrap();
    let mut response = client.get(&server.url("/f")).send().await.unwrap();
    let mut body = Vec::new();
    let mut dropped = 0;
    while body.len() < data.len() / 2 {
        match fileid_rt::time::timeout(Duration::ZERO, response.chunk()).await {
            Ok(piece) => body.extend_from_slice(&piece.unwrap().unwrap()),
            Err(_) => dropped += 1,
        }
    }
    assert!(dropped > 0);
    let (mut response, body) = fileid_rt::task::spawn_blocking(move || {
        while let Some(piece) = response.chunk_blocking().unwrap() {
            body.extend_from_slice(&piece);
        }
        (response, body)
    })
    .await
    .unwrap();
    assert_eq!(body, *data);
    assert_eq!(response.chunk().await.unwrap(), None);
}

#[fileid_rt::test]
async fn chunked_bodies_are_reassembled() {
    let payload = sample(100_000);
    let body = payload.to_vec();
    let server = TestServer::https(move |_| Reply::new(200, body.clone()).chunked(777)).await;
    let client = trusting_test_ca().build().unwrap();
    let response = client.get(&server.url("/")).send().await.unwrap();
    assert_eq!(response.content_length(), None);
    assert_eq!(read_all(response).await.unwrap(), *payload);
}

#[fileid_rt::test]
async fn range_requests_return_partial_content_and_416_past_the_end() {
    let data = sample(10_000);
    let server = TestServer::https(file_handler(data.clone())).await;
    let client = trusting_test_ca().build().unwrap();
    let partial = client
        .get(&server.url("/f"))
        .header("Range", "bytes=100-199")
        .send()
        .await
        .unwrap();
    assert_eq!(partial.status().as_u16(), 206);
    assert_eq!(
        partial.headers().get("content-range"),
        Some("bytes 100-199/10000")
    );
    assert_eq!(read_all(partial).await.unwrap(), &data[100..200]);
    let beyond = client
        .get(&server.url("/f"))
        .header("Range", "bytes=20000-")
        .send()
        .await
        .unwrap();
    assert_eq!(beyond.status().as_u16(), 416);
    assert!(read_all(beyond).await.unwrap().is_empty());
}

#[fileid_rt::test]
async fn head_reports_the_resource_length_without_a_body() {
    let server = TestServer::https(file_handler(sample(54_321))).await;
    let client = trusting_test_ca().build().unwrap();
    let response = client.head(&server.url("/f")).send().await.unwrap();
    assert_eq!(response.content_length(), Some(54_321));
    assert_eq!(response.headers().get("accept-ranges"), Some("bytes"));
    assert!(read_all(response).await.unwrap().is_empty());
    read_all(client.get(&server.url("/f")).send().await.unwrap())
        .await
        .unwrap();
    assert_eq!(server.stats.connections.load(Ordering::SeqCst), 1);
}

#[fileid_rt::test]
async fn twelve_parallel_ranges_reassemble_the_file() {
    let data = sample(3_000_000);
    let server = TestServer::https(file_handler(data.clone())).await;
    let client = trusting_test_ca().build().unwrap();
    let part = data.len() / 12;
    let mut tasks = Vec::new();
    for i in 0..12 {
        let (client, url) = (client.clone(), server.url("/f"));
        let (start, end) = (
            i * part,
            if i == 11 {
                data.len() - 1
            } else {
                (i + 1) * part - 1
            },
        );
        tasks.push(fileid_rt::spawn(async move {
            let response = client
                .get(&url)
                .header("Range", &format!("bytes={start}-{end}"))
                .send()
                .await
                .unwrap();
            assert_eq!(response.status().as_u16(), 206);
            read_all(response).await.unwrap()
        }));
    }
    let mut assembled = Vec::new();
    for task in tasks {
        assembled.extend(task.await.unwrap());
    }
    assert_eq!(assembled, *data);
}

fn allow_port(port: u16) -> impl Fn(&Url) -> bool + Send + Sync + 'static {
    move |url| {
        url.scheme() == crate::Scheme::Https && url.host() == "localhost" && url.port() == port
    }
}

#[fileid_rt::test]
async fn redirects_to_allowed_targets_are_followed() {
    let target =
        TestServer::https(|request| Reply::new(200, format!("landed {}", request.target))).await;
    let location = target.url("/final");
    let origin =
        TestServer::https(move |_| Reply::new(302, "").header("Location", &location)).await;
    let client = trusting_test_ca()
        .redirect(RedirectPolicy::limited(10, allow_port(target.port())))
        .build()
        .unwrap();
    let response = client.get(&origin.url("/start")).send().await.unwrap();
    assert_eq!(read_all(response).await.unwrap(), b"landed /final");
}

#[fileid_rt::test]
async fn redirects_off_the_allowlist_come_back_as_the_redirect_response() {
    let elsewhere = TestServer::https(|_| Reply::new(200, "should not be fetched")).await;
    let location = elsewhere.url("/");
    let origin =
        TestServer::https(move |_| Reply::new(302, "").header("Location", &location)).await;
    let client = trusting_test_ca()
        .redirect(RedirectPolicy::limited(10, allow_port(origin.port())))
        .build()
        .unwrap();
    let response = client.get(&origin.url("/")).send().await.unwrap();
    assert_eq!(response.status().as_u16(), 302);
    assert_eq!(elsewhere.stats.requests.load(Ordering::SeqCst), 0);
    assert_eq!(elsewhere.stats.connections.load(Ordering::SeqCst), 0);
}

#[fileid_rt::test]
async fn a_redirect_downgrading_to_plain_http_is_refused_by_a_scheme_checking_policy() {
    let plain = TestServer::http(|_| Reply::new(200, "plaintext")).await;
    let location = plain.url("/");
    let origin =
        TestServer::https(move |_| Reply::new(301, "").header("Location", &location)).await;
    let client = trusting_test_ca()
        .redirect(RedirectPolicy::limited(10, |url| {
            url.scheme() == crate::Scheme::Https
        }))
        .build()
        .unwrap();
    let response = client.get(&origin.url("/")).send().await.unwrap();
    assert_eq!(response.status().as_u16(), 301);
    assert_eq!(plain.stats.connections.load(Ordering::SeqCst), 0);
}

#[fileid_rt::test]
async fn a_redirect_loop_stops_at_the_limit() {
    let server =
        TestServer::https(|request| Reply::new(302, "").header("Location", &request.target)).await;
    let client = trusting_test_ca()
        .redirect(RedirectPolicy::limited(3, |_| true))
        .build()
        .unwrap();
    let response = client.get(&server.url("/loop")).send().await.unwrap();
    assert_eq!(response.status().as_u16(), 302);
    assert_eq!(server.stats.requests.load(Ordering::SeqCst), 4);
}

#[fileid_rt::test]
async fn relative_locations_resolve_against_the_request_url() {
    let server = TestServer::https(|request| match request.target.as_str() {
        "/a/b" => Reply::new(302, "").header("Location", "c?x=1"),
        other => Reply::new(200, other.to_string()),
    })
    .await;
    let client = trusting_test_ca()
        .redirect(RedirectPolicy::limited(5, |_| true))
        .build()
        .unwrap();
    let response = client.get(&server.url("/a/b")).send().await.unwrap();
    assert_eq!(read_all(response).await.unwrap(), b"/a/c?x=1");
}

#[fileid_rt::test]
async fn credentials_are_not_sent_across_origins_on_redirect() {
    let target = TestServer::https(|request| {
        Reply::new(
            200,
            request
                .header("authorization")
                .unwrap_or("none")
                .to_string(),
        )
    })
    .await;
    let location = target.url("/");
    let origin =
        TestServer::https(move |_| Reply::new(307, "").header("Location", &location)).await;
    let client = trusting_test_ca()
        .redirect(RedirectPolicy::limited(5, |_| true))
        .build()
        .unwrap();
    let response = client
        .get(&origin.url("/"))
        .bearer_auth("secret")
        .send()
        .await
        .unwrap();
    assert_eq!(read_all(response).await.unwrap(), b"none");
}

#[fileid_rt::test]
async fn a_chain_that_does_not_end_at_a_trusted_root_fails_with_unknown_issuer() {
    let server = TestServer::https(|_| Reply::new(200, "never delivered")).await;
    let client = Client::builder()
        .no_proxy()
        .trust_roots(TrustRoots::from_pem([AMAZON_ROOT_PEM]).unwrap())
        .build()
        .unwrap();
    let error = client
        .get(&server.url("/"))
        .send()
        .await
        .expect_err("handshake must fail");
    let chain = error_chain(&error);
    assert!(chain.contains("UnknownIssuer"), "{chain}");
    assert_eq!(server.stats.requests.load(Ordering::SeqCst), 0);
}

#[fileid_rt::test]
async fn the_system_roots_hold_only_the_operating_systems_roots() {
    let server = TestServer::https(|_| Reply::new(200, "never delivered")).await;
    let client = Client::builder()
        .no_proxy()
        .trust_roots(TrustRoots::system())
        .build()
        .unwrap();
    let error = client
        .get(&server.url("/"))
        .send()
        .await
        .expect_err("the test root is in no OS store");
    assert!(error_chain(&error).contains("UnknownIssuer"));
    assert_eq!(server.stats.requests.load(Ordering::SeqCst), 0);
}

#[fileid_rt::test]
async fn trusting_no_roots_fails_every_https_request() {
    let server = TestServer::https(|_| Reply::new(200, "never delivered")).await;
    let client = Client::builder()
        .no_proxy()
        .trust_roots(TrustRoots::empty())
        .build()
        .unwrap();
    let error = client
        .get(&server.url("/"))
        .send()
        .await
        .expect_err("handshake must fail");
    assert!(error_chain(&error).contains("UnknownIssuer"));
}

#[fileid_rt::test]
async fn a_certificate_for_another_name_is_refused() {
    let server = TestServer::https(|_| Reply::new(200, "never delivered")).await;
    let client = trusting_test_ca().build().unwrap();
    let wrong_name = format!("https://example.invalid:{}/", server.port());
    let error = client
        .get(&wrong_name)
        .send()
        .await
        .expect_err("must not connect");
    assert!(matches!(error, Error::Connect(_)), "{error}");
}

fn error_chain(error: &(dyn std::error::Error + 'static)) -> String {
    let mut text = error.to_string();
    let mut source = error.source();
    while let Some(next) = source {
        text.push_str(": ");
        text.push_str(&next.to_string());
        source = next.source();
    }
    text
}

#[test]
fn pem_without_a_certificate_is_a_configuration_error() {
    assert!(matches!(
        TrustRoots::from_pem([&b"not a certificate"[..]]),
        Err(Error::Config(_))
    ));
}

#[fileid_rt::test]
async fn a_silent_server_hits_the_read_timeout() {
    let server = TestServer::http(|_| Reply::stall()).await;
    let client = Client::builder()
        .no_proxy()
        .read_timeout(Duration::from_millis(200))
        .build()
        .unwrap();
    let error = client
        .get(&server.url("/"))
        .send()
        .await
        .expect_err("must time out");
    assert!(error.is_timeout(), "{error}");
}

#[fileid_rt::test]
async fn the_read_timeout_restarts_with_every_chunk_so_slow_but_steady_bodies_finish() {
    let data = sample(300_000);
    let server = TestServer::http(file_handler(data.clone())).await;
    let client = Client::builder()
        .no_proxy()
        .read_timeout(Duration::from_millis(300))
        .build()
        .unwrap();
    let mut response = client.get(&server.url("/")).send().await.unwrap();
    let mut total = 0;
    while let Some(piece) = response.chunk().await.unwrap() {
        total += piece.len();
        fileid_rt::time::sleep(Duration::from_millis(100)).await;
    }
    assert_eq!(total, data.len());
}

#[fileid_rt::test]
async fn the_total_timeout_also_bounds_a_handshake_that_never_finishes() {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let held = std::thread::spawn(move || listener.accept().map(|(socket, _)| socket));
    let client = Client::builder()
        .no_proxy()
        .timeout(Duration::from_millis(150))
        .build()
        .unwrap();
    let started = std::time::Instant::now();
    let error = client
        .get(&format!("https://127.0.0.1:{port}/"))
        .send()
        .await
        .expect_err("must time out");
    assert!(error.is_timeout(), "{error}");
    assert_eq!(error.to_string(), "request exceeded its time limit");
    assert!(
        started.elapsed() < Duration::from_secs(2),
        "{:?}",
        started.elapsed()
    );
    drop(held.join());
}

#[fileid_rt::test]
async fn the_total_timeout_caps_the_whole_request() {
    let server = TestServer::http(|_| Reply::stall()).await;
    let client = Client::builder()
        .no_proxy()
        .timeout(Duration::from_millis(150))
        .build()
        .unwrap();
    let started = std::time::Instant::now();
    let error = client
        .get(&server.url("/"))
        .send()
        .await
        .expect_err("must time out");
    assert!(error.is_timeout());
    assert!(started.elapsed() < Duration::from_secs(2));
}

#[fileid_rt::test]
async fn a_per_request_timeout_overrides_the_client_default() {
    let server = TestServer::http(|_| Reply::stall()).await;
    let client = Client::builder()
        .no_proxy()
        .timeout(Duration::from_secs(60))
        .build()
        .unwrap();
    let error = client
        .get(&server.url("/"))
        .timeout(Duration::from_millis(100))
        .send()
        .await
        .err()
        .unwrap();
    assert!(error.is_timeout());
}

#[fileid_rt::test]
async fn a_refused_connection_is_a_connect_error() {
    let port = {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        listener.local_addr().unwrap().port()
    };
    let client = Client::builder().no_proxy().build().unwrap();
    let error = client
        .get(&format!("http://127.0.0.1:{port}/"))
        .send()
        .await
        .err()
        .unwrap();
    assert!(matches!(error, Error::Connect(_)));
}

async fn failure_of(raw: &[u8]) -> Error {
    let reply = raw.to_vec();
    let server = TestServer::http(move |_| Reply::raw(reply.clone())).await;
    let client = Client::builder().no_proxy().build().unwrap();
    match client.get(&server.url("/")).send().await {
        Err(e) => e,
        Ok(response) => read_all(response)
            .await
            .expect_err("a malformed response must fail somewhere"),
    }
}

#[fileid_rt::test]
async fn malformed_responses_are_rejected() {
    for raw in [
        &b"NOT HTTP\r\n\r\n"[..],
        b"HTTP/1.1 200 OK\r\nContent-Length: 3\r\nContent-Length: 4\r\n\r\nabc",
        b"HTTP/1.1 200 OK\r\nContent-Length: 3\r\nTransfer-Encoding: chunked\r\n\r\n3\r\nabc\r\n0\r\n\r\n",
        b"HTTP/1.1 200 OK\r\nBad Header\r\n\r\n",
        b"HTTP/1.1 200 OK\r\nContent-Length: 10\r\n\r\nshort",
        b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\nzz\r\n",
        b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n5\r\nabc",
    ] {
        let error = failure_of(raw).await;
        assert!(matches!(error, Error::Protocol(_) | Error::Io(_)), "{:?} gave {error:?}", String::from_utf8_lossy(raw));
    }
}

#[fileid_rt::test]
async fn an_oversized_head_is_rejected_without_buffering_it() {
    let mut raw = b"HTTP/1.1 200 OK\r\nX: ".to_vec();
    raw.extend(std::iter::repeat_n(b'a', 1_000_000));
    assert!(matches!(
        failure_of(&raw).await,
        Error::Protocol(ProtocolError::HeadTooLarge)
    ));
}

#[fileid_rt::test]
async fn a_body_without_a_length_runs_to_the_end_of_the_connection() {
    let server = TestServer::http(|_| {
        Reply::raw(&b"HTTP/1.1 200 OK\r\nConnection: close\r\n\r\nuntil close"[..])
    })
    .await;
    let client = Client::builder().no_proxy().build().unwrap();
    let response = client.get(&server.url("/")).send().await.unwrap();
    assert_eq!(read_all(response).await.unwrap(), b"until close");
}

#[fileid_rt::test]
async fn interim_responses_are_skipped() {
    let server = TestServer::http(|_| Reply::raw(&b"HTTP/1.1 100 Continue\r\n\r\nHTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nok"[..])).await;
    let client = Client::builder().no_proxy().build().unwrap();
    let response = client.get(&server.url("/")).send().await.unwrap();
    assert_eq!(read_all(response).await.unwrap(), b"ok");
}

#[fileid_rt::test]
async fn request_headers_cannot_inject_lines_or_override_framing() {
    let client = Client::builder().no_proxy().build().unwrap();
    for (name, value) in [
        ("X-A", "b\r\nInjected: yes"),
        ("X-A", "b\nc"),
        ("Bad Name", "v"),
        ("Host", "evil.example"),
        ("Content-Length", "5"),
        ("Transfer-Encoding", "chunked"),
        ("Connection", "upgrade"),
    ] {
        let result = client
            .get("http://127.0.0.1:9/")
            .header(name, value)
            .send()
            .await;
        assert!(
            matches!(result, Err(Error::InvalidHeader(_))),
            "{name}: {value:?}"
        );
    }
}

#[fileid_rt::test]
async fn post_sends_the_body_and_bearer_token_and_never_follows_redirects_by_default() {
    let server = TestServer::http(|request| {
        let reply = format!(
            "{} {} {}",
            request.method,
            request.header("authorization").unwrap_or(""),
            request.body.len()
        );
        match request.target.as_str() {
            "/redirect" => Reply::new(302, "").header("Location", "/echo"),
            _ => Reply::new(200, reply).header(
                "X-Content-Type",
                request.header("content-type").unwrap_or(""),
            ),
        }
    })
    .await;
    let client = Client::builder()
        .no_proxy()
        .timeout(Duration::from_secs(5))
        .build()
        .unwrap();
    let response = client
        .post(&server.url("/echo"))
        .bearer_auth("token")
        .header("content-type", "application/json")
        .body(vec![b'x'; 70_000])
        .send()
        .await
        .unwrap();
    assert_eq!(
        response.headers().get("x-content-type"),
        Some("application/json")
    );
    assert_eq!(
        read_all(response).await.unwrap(),
        b"POST Bearer token 70000"
    );
    let redirect = client.get(&server.url("/redirect")).send().await.unwrap();
    assert!(redirect.status().is_redirection());
}

#[fileid_rt::test]
async fn post_following_a_303_becomes_a_get_without_a_body() {
    let server = TestServer::http(|request| match request.target.as_str() {
        "/submit" => Reply::new(303, "").header("Location", "/result"),
        _ => Reply::new(200, format!("{} {}", request.method, request.body.len())),
    })
    .await;
    let client = Client::builder()
        .no_proxy()
        .redirect(RedirectPolicy::limited(2, |_| true))
        .build()
        .unwrap();
    let response = client
        .post(&server.url("/submit"))
        .body(b"payload".to_vec())
        .send()
        .await
        .unwrap();
    assert_eq!(read_all(response).await.unwrap(), b"GET 0");
}

#[fileid_rt::test]
async fn https_goes_through_an_http_proxy_with_connect() {
    let origin = TestServer::https(|_| Reply::new(200, "via tunnel")).await;
    let proxy = connect_proxy(Some("Basic dXNlcjpwYXNz")).await;
    let config =
        ProxyConfig::all(&format!("http://user:pass@127.0.0.1:{}", proxy.port), None).unwrap();
    let client = Client::builder()
        .proxy(config)
        .trust_roots(TrustRoots::from_pem([TEST_CA_PEM]).unwrap())
        .build()
        .unwrap();
    let response = client.get(&origin.url("/")).send().await.unwrap();
    assert_eq!(read_all(response).await.unwrap(), b"via tunnel");
    assert_eq!(proxy.connects.load(Ordering::SeqCst), 1);
}

#[fileid_rt::test]
async fn a_proxy_refusing_connect_is_a_proxy_error() {
    let origin = TestServer::https(|_| Reply::new(200, "unreachable")).await;
    let proxy = connect_proxy(Some("Basic d3Jvbmc6d3Jvbmc=")).await;
    let config =
        ProxyConfig::all(&format!("http://user:pass@127.0.0.1:{}", proxy.port), None).unwrap();
    let client = Client::builder()
        .proxy(config)
        .trust_roots(TrustRoots::from_pem([TEST_CA_PEM]).unwrap())
        .build()
        .unwrap();
    let error = client.get(&origin.url("/")).send().await.unwrap_err();
    assert!(matches!(error, Error::Proxy(_)), "{error}");
    assert_eq!(origin.stats.connections.load(Ordering::SeqCst), 0);
}

#[fileid_rt::test]
async fn plain_http_through_a_proxy_uses_the_absolute_form() {
    let proxy = TestServer::http(|request| Reply::new(200, request.target.clone())).await;
    let config = ProxyConfig::all(&format!("http://127.0.0.1:{}", proxy.port()), None).unwrap();
    let client = Client::builder().proxy(config).build().unwrap();
    let response = client
        .get("http://files.example:8080/a/b?c=d")
        .send()
        .await
        .unwrap();
    assert_eq!(
        read_all(response).await.unwrap(),
        b"http://files.example:8080/a/b?c=d"
    );
}

#[fileid_rt::test]
async fn bypassed_hosts_skip_the_proxy() {
    let origin = TestServer::http(|_| Reply::new(200, "direct")).await;
    let proxy = TestServer::http(|_| Reply::new(200, "proxied")).await;
    let config = ProxyConfig::all(
        &format!("http://127.0.0.1:{}", proxy.port()),
        Some("localhost"),
    )
    .unwrap();
    let client = Client::builder().proxy(config).build().unwrap();
    let response = client.get(&origin.url("/")).send().await.unwrap();
    assert_eq!(read_all(response).await.unwrap(), b"direct");
    assert_eq!(proxy.stats.requests.load(Ordering::SeqCst), 0);
}

#[fileid_rt::test]
async fn an_unreachable_proxy_fails_closed_instead_of_connecting_directly() {
    let origin = TestServer::https(|_| Reply::new(200, "should not be fetched")).await;
    let config = ProxyConfig::all("http://127.0.0.1:9", None).unwrap();
    let client = Client::builder()
        .proxy(config)
        .trust_roots(TrustRoots::from_pem([TEST_CA_PEM]).unwrap())
        .build()
        .unwrap();
    assert!(client.get(&origin.url("/")).send().await.is_err());
    assert_eq!(origin.stats.connections.load(Ordering::SeqCst), 0);
}

struct ConnectProxy {
    port: u16,
    connects: Arc<std::sync::atomic::AtomicUsize>,
}

async fn connect_proxy(expected_authorization: Option<&'static str>) -> ConnectProxy {
    use std::io::{Read, Write};
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let connects = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let counted = connects.clone();
    std::thread::spawn(move || {
        for client in listener.incoming() {
            let Ok(mut client) = client else { return };
            let counted = counted.clone();
            std::thread::spawn(move || {
                let mut head = Vec::new();
                let mut byte = [0u8; 1];
                while !head.ends_with(b"\r\n\r\n") {
                    if client.read_exact(&mut byte).is_err() {
                        return;
                    }
                    head.push(byte[0]);
                }
                let text = String::from_utf8_lossy(&head).into_owned();
                let authorized = expected_authorization
                    .is_none_or(|a| text.contains(&format!("Proxy-Authorization: {a}")));
                let Some(target) = text
                    .strip_prefix("CONNECT ")
                    .and_then(|t| t.split(' ').next())
                    .filter(|_| authorized)
                else {
                    let _ = client.write_all(
                        b"HTTP/1.1 407 Proxy Authentication Required\r\nContent-Length: 0\r\n\r\n",
                    );
                    return;
                };
                let Ok(upstream) =
                    std::net::TcpStream::connect(target.replace("localhost", "127.0.0.1"))
                else {
                    return;
                };
                counted.fetch_add(1, Ordering::SeqCst);
                let _ = client.write_all(b"HTTP/1.1 200 Connection Established\r\n\r\n");
                let (mut client_read, mut upstream_write) =
                    (client.try_clone().unwrap(), upstream.try_clone().unwrap());
                let forward = std::thread::spawn(move || {
                    let _ = std::io::copy(&mut client_read, &mut upstream_write);
                    let _ = upstream_write.shutdown(std::net::Shutdown::Write);
                });
                let (mut upstream_read, mut client_write) = (upstream, client);
                let _ = std::io::copy(&mut upstream_read, &mut client_write);
                let _ = client_write.shutdown(std::net::Shutdown::Write);
                let _ = forward.join();
            });
        }
    });
    ConnectProxy { port, connects }
}

#[fileid_rt::test]
async fn dropping_a_pending_request_closes_its_connection() {
    use std::io::Read;
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let (closed_tx, closed_rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let (mut socket, _) = listener.accept().unwrap();
        let mut head = Vec::new();
        let mut byte = [0u8; 1];
        while !head.ends_with(b"\r\n\r\n") {
            socket.read_exact(&mut byte).unwrap();
            head.push(byte[0]);
        }
        socket
            .set_read_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        let _ = closed_tx.send(socket.read(&mut byte).map(|n| n == 0).unwrap_or(true));
    });
    let client = Client::builder().no_proxy().build().unwrap();
    let pending = client.get(&format!("http://127.0.0.1:{port}/")).send();
    assert!(
        fileid_rt::time::timeout(Duration::from_millis(100), pending)
            .await
            .is_err()
    );
    let closed = closed_rx.recv_timeout(Duration::from_secs(2)).unwrap();
    assert!(closed, "the server must see the connection close");
}

#[test]
fn blocking_requests_read_the_same_bodies() {
    let data = sample(200_000);
    let server = fileid_rt::runtime::Builder::new_current_thread()
        .build()
        .unwrap()
        .block_on(TestServer::https(file_handler(data.clone())));
    let client = trusting_test_ca().build().unwrap();
    let mut response = client.get(&server.url("/")).send_blocking().unwrap();
    let mut body = Vec::new();
    while let Some(piece) = response.chunk_blocking().unwrap() {
        body.extend_from_slice(&piece);
    }
    assert!(body == *data);
    let response = client.get(&server.url("/")).send_blocking().unwrap();
    assert!(response.status().is_success());
    assert_eq!(server.stats.connections.load(Ordering::SeqCst), 1);
}
