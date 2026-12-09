use crate::conn::{self, Abort, Conn, Limits};
use crate::error::{Error, Phase, Result};
use crate::pool::{Key, Pool};
use crate::proxy::{ProxyConfig, ProxyTarget};
use crate::response::{Response, Reuse};
use crate::tls::TrustRoots;
use crate::url::{Scheme, Url};
use std::sync::Arc;
use std::time::{Duration, Instant};

const REDIRECT_BODY_DISCARD_LIMIT: u64 = 64 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Method {
    Get,
    Head,
    Post,
}

impl Method {
    fn as_str(self) -> &'static str {
        match self {
            Method::Get => "GET",
            Method::Head => "HEAD",
            Method::Post => "POST",
        }
    }
}

type RedirectCheck = Arc<dyn Fn(&Url) -> bool + Send + Sync>;

/// Whether and where a client follows redirects. A refused redirect is returned to the caller as the 3xx response.
#[derive(Clone, Default)]
pub struct RedirectPolicy(Option<(usize, RedirectCheck)>);

impl RedirectPolicy {
    pub fn none() -> Self {
        Self(None)
    }

    /// Follows at most `max` redirects, each only if `allow` accepts the target URL.
    pub fn limited(max: usize, allow: impl Fn(&Url) -> bool + Send + Sync + 'static) -> Self {
        Self(Some((max, Arc::new(allow))))
    }
}

struct Inner {
    user_agent: Option<String>,
    connect_timeout: Duration,
    read_timeout: Option<Duration>,
    timeout: Option<Duration>,
    redirect: RedirectPolicy,
    proxy: ProxyConfig,
    tls: Arc<rustls::ClientConfig>,
    pool: Arc<Pool>,
}

/// An HTTP/1.1 client. Cloning is cheap and clones share one connection pool.
#[derive(Clone)]
pub struct Client {
    inner: Arc<Inner>,
}

pub struct ClientBuilder {
    user_agent: Option<String>,
    connect_timeout: Duration,
    read_timeout: Option<Duration>,
    timeout: Option<Duration>,
    redirect: RedirectPolicy,
    proxy: Option<ProxyConfig>,
    roots: Option<TrustRoots>,
    pool_max_idle_per_host: usize,
    pool_idle_timeout: Duration,
}

impl Client {
    pub fn builder() -> ClientBuilder {
        ClientBuilder {
            user_agent: None,
            connect_timeout: Duration::from_secs(30),
            read_timeout: None,
            timeout: None,
            redirect: RedirectPolicy::none(),
            proxy: None,
            roots: None,
            pool_max_idle_per_host: 8,
            pool_idle_timeout: Duration::from_secs(60),
        }
    }

    pub fn get(&self, url: &str) -> RequestBuilder {
        self.request(Method::Get, url)
    }

    pub fn head(&self, url: &str) -> RequestBuilder {
        self.request(Method::Head, url)
    }

    pub fn post(&self, url: &str) -> RequestBuilder {
        self.request(Method::Post, url)
    }

    fn request(&self, method: Method, url: &str) -> RequestBuilder {
        RequestBuilder {
            client: self.clone(),
            method,
            url: Url::parse(url),
            headers: Vec::new(),
            body: None,
            timeout: None,
        }
    }
}

impl ClientBuilder {
    pub fn user_agent(mut self, value: &str) -> Self {
        self.user_agent = Some(value.to_string());
        self
    }

    pub fn connect_timeout(mut self, timeout: Duration) -> Self {
        self.connect_timeout = timeout;
        self
    }

    /// Fails a request when no bytes arrive for this long, however long the whole transfer takes.
    pub fn read_timeout(mut self, timeout: Duration) -> Self {
        self.read_timeout = Some(timeout);
        self
    }

    /// Limits each request, including reading its body, to this long.
    pub fn timeout(mut self, timeout: Duration) -> Self {
        self.timeout = Some(timeout);
        self
    }

    pub fn redirect(mut self, policy: RedirectPolicy) -> Self {
        self.redirect = policy;
        self
    }

    /// Without this call the client reads the proxy settings from the process environment.
    pub fn proxy(mut self, proxy: ProxyConfig) -> Self {
        self.proxy = Some(proxy);
        self
    }

    pub fn no_proxy(self) -> Self {
        self.proxy(ProxyConfig::none())
    }

    /// Without this call the client trusts the system roots.
    pub fn trust_roots(mut self, roots: TrustRoots) -> Self {
        self.roots = Some(roots);
        self
    }

    /// Zero disables connection reuse: every request opens a connection and asks the server to close it.
    pub fn pool_max_idle_per_host(mut self, max: usize) -> Self {
        self.pool_max_idle_per_host = max;
        self
    }

    pub fn pool_idle_timeout(mut self, timeout: Duration) -> Self {
        self.pool_idle_timeout = timeout;
        self
    }

    pub fn build(self) -> Result<Client> {
        let proxy = match self.proxy {
            Some(proxy) => proxy,
            None => ProxyConfig::from_env()?,
        };
        let tls = self
            .roots
            .unwrap_or_else(TrustRoots::system)
            .client_config()?;
        Ok(Client {
            inner: Arc::new(Inner {
                user_agent: self.user_agent,
                connect_timeout: self.connect_timeout,
                read_timeout: self.read_timeout,
                timeout: self.timeout,
                redirect: self.redirect,
                proxy,
                tls,
                pool: Arc::new(Pool::new(
                    self.pool_max_idle_per_host,
                    self.pool_idle_timeout,
                )),
            }),
        })
    }
}

pub struct RequestBuilder {
    client: Client,
    method: Method,
    url: Result<Url>,
    headers: Vec<(String, String)>,
    body: Option<Vec<u8>>,
    timeout: Option<Duration>,
}

impl RequestBuilder {
    pub fn header(mut self, name: &str, value: &str) -> Self {
        self.headers
            .push((name.to_ascii_lowercase(), value.to_string()));
        self
    }

    pub fn bearer_auth(self, token: &str) -> Self {
        self.header("authorization", &format!("Bearer {token}"))
    }

    pub fn body(mut self, body: Vec<u8>) -> Self {
        self.body = Some(body);
        self
    }

    /// Overrides the client's per-request time limit.
    pub fn timeout(mut self, timeout: Duration) -> Self {
        self.timeout = Some(timeout);
        self
    }

    /// Sends the request on the blocking pool and waits for the response head. Dropping the future cancels the request and closes its connection.
    pub async fn send(self) -> Result<Response> {
        let abort = Abort::default();
        let on_drop = abort.on_drop();
        let sent = fileid_rt::task::spawn_blocking(move || self.send_with(Some(&abort))).await;
        on_drop.disarm();
        sent.map_err(|e| Error::Io(e.into()))?
    }

    /// Sends the request on this thread and blocks until the response head arrives.
    pub fn send_blocking(self) -> Result<Response> {
        self.send_with(None)
    }

    fn send_with(self, abort: Option<&Abort>) -> Result<Response> {
        for (name, value) in &self.headers {
            validate_header(name, value)?;
        }
        let client = self.client;
        let timeout = self.timeout.or(client.inner.timeout);
        let limits = Limits {
            read_timeout: client.inner.read_timeout,
            deadline: timeout.map(|t| Instant::now() + t),
        };
        client.execute(
            self.method,
            self.url?,
            self.headers,
            self.body,
            limits,
            abort,
        )
    }
}

fn validate_header(name: &str, value: &str) -> Result<()> {
    const MANAGED: [&str; 5] = [
        "host",
        "content-length",
        "connection",
        "transfer-encoding",
        "proxy-authorization",
    ];
    let token = !name.is_empty()
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"!#$%&'*+-.^_`|~".contains(&b));
    if !token || MANAGED.contains(&name) {
        return Err(Error::InvalidHeader("name is not allowed"));
    }
    if value.bytes().any(|b| (b < 0x20 && b != b'\t') || b == 0x7f) {
        return Err(Error::InvalidHeader("value contains a control character"));
    }
    Ok(())
}

impl Client {
    fn execute(
        &self,
        mut method: Method,
        mut url: Url,
        mut headers: Vec<(String, String)>,
        mut body: Option<Vec<u8>>,
        limits: Limits,
        abort: Option<&Abort>,
    ) -> Result<Response> {
        let mut redirects = 0;
        loop {
            let response = self.exchange(method, &url, &headers, body.as_deref(), limits, abort)?;
            let Some((max, allow)) = &self.inner.redirect.0 else {
                return Ok(response);
            };
            let status = response.status().as_u16();
            let next = response
                .headers()
                .get("location")
                .filter(|_| matches!(status, 301 | 302 | 303 | 307 | 308) && redirects < *max)
                .and_then(|location| url.join(location).ok())
                .filter(|next| allow(next));
            let Some(next) = next else {
                return Ok(response);
            };
            response.discard(REDIRECT_BODY_DISCARD_LIMIT);
            if matches!(status, 301..=303) && method == Method::Post {
                method = Method::Get;
                body = None;
                headers.retain(|(name, _)| name != "content-type");
            }
            if (next.scheme(), next.host(), next.port()) != (url.scheme(), url.host(), url.port()) {
                headers.retain(|(name, _)| name != "authorization");
            }
            url = next;
            redirects += 1;
        }
    }

    fn exchange(
        &self,
        method: Method,
        url: &Url,
        headers: &[(String, String)],
        body: Option<&[u8]>,
        limits: Limits,
        abort: Option<&Abort>,
    ) -> Result<Response> {
        let proxy = self.inner.proxy.for_url(url);
        let key = Key {
            scheme: url.scheme(),
            host: url.host().to_string(),
            port: url.port(),
            proxied: proxy.is_some(),
        };
        let request = self.encode_request(method, url, headers, body, proxy);
        loop {
            let reused = self.inner.pool.take(&key);
            let was_reused = reused.is_some();
            let mut conn = match reused {
                Some(conn) => {
                    if let Some(abort) = abort {
                        abort.arm(&conn)?;
                    }
                    conn
                }
                None => conn::connect(
                    url,
                    proxy,
                    &self.inner.tls,
                    self.inner.connect_timeout,
                    limits.deadline,
                    abort,
                )?,
            };
            let outcome = send_and_read_head(&mut conn, &request, body, limits);
            match outcome {
                Ok(head) => {
                    let reuse = self.inner.pool.enabled().then(|| Reuse {
                        pool: self.inner.pool.clone(),
                        key: key.clone(),
                    });
                    return Response::new(head, method == Method::Head, conn, limits, reuse);
                }
                Err(e) if was_reused && method != Method::Post && e.closed_before_response() => {
                    continue;
                }
                Err(e) => return Err(e),
            }
        }
    }

    fn encode_request(
        &self,
        method: Method,
        url: &Url,
        headers: &[(String, String)],
        body: Option<&[u8]>,
        proxy: Option<&ProxyTarget>,
    ) -> Vec<u8> {
        let via_proxy_in_absolute_form = proxy.is_some() && url.scheme() == Scheme::Http;
        let target = if via_proxy_in_absolute_form {
            url.to_string()
        } else {
            url.target().to_string()
        };
        let mut head = format!(
            "{} {target} HTTP/1.1\r\nHost: {}\r\nAccept: */*\r\n",
            method.as_str(),
            url.authority()
        );
        if let Some(agent) = &self.inner.user_agent {
            head.push_str(&format!("User-Agent: {agent}\r\n"));
        }
        for (name, value) in headers {
            head.push_str(&format!("{name}: {value}\r\n"));
        }
        if let Some(credentials) = proxy
            .filter(|_| via_proxy_in_absolute_form)
            .and_then(|p| p.authorization.as_ref())
        {
            head.push_str(&format!("Proxy-Authorization: {credentials}\r\n"));
        }
        if method == Method::Post || body.is_some() {
            head.push_str(&format!(
                "Content-Length: {}\r\n",
                body.map_or(0, <[u8]>::len)
            ));
        }
        if !self.inner.pool.enabled() {
            head.push_str("Connection: close\r\n");
        }
        head.push_str("\r\n");
        head.into_bytes()
    }
}

fn send_and_read_head(
    conn: &mut Conn,
    request: &[u8],
    body: Option<&[u8]>,
    limits: Limits,
) -> Result<crate::head::Head> {
    limits.run(conn, Phase::Write, |c| c.write_all(request))?;
    if let Some(body) = body {
        limits.run(conn, Phase::Write, |c| c.write_all(body))?;
    }
    limits.run(conn, Phase::Write, Conn::flush)?;
    conn.read_head(&limits)
}
