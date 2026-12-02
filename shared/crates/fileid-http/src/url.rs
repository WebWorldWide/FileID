use crate::error::{Error, Result};
use std::fmt;
use std::net::Ipv6Addr;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Scheme {
    Http,
    Https,
}

impl Scheme {
    pub fn as_str(self) -> &'static str {
        match self {
            Scheme::Http => "http",
            Scheme::Https => "https",
        }
    }

    pub fn default_port(self) -> u16 {
        match self {
            Scheme::Http => 80,
            Scheme::Https => 443,
        }
    }
}

/// An absolute http or https URL with an ASCII host, no userinfo and no fragment.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Url {
    scheme: Scheme,
    host: String,
    port: u16,
    target: String,
}

impl Url {
    pub fn parse(input: &str) -> Result<Url> {
        let (scheme, rest) = split_scheme(input)?;
        check_characters(rest)?;
        let authority_end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
        let (authority, tail) = rest.split_at(authority_end);
        let (host, port) = parse_authority(authority, scheme)?;
        Ok(Url {
            scheme,
            host,
            port,
            target: normalize_target(tail),
        })
    }

    pub fn scheme(&self) -> Scheme {
        self.scheme
    }

    /// Lowercase host; IPv6 literals are returned without brackets.
    pub fn host(&self) -> &str {
        &self.host
    }

    pub fn port(&self) -> u16 {
        self.port
    }

    /// Path and query, always starting with `/`.
    pub fn target(&self) -> &str {
        &self.target
    }

    /// `host` or `host:port` as it appears in a Host header; the port is omitted when it is the scheme default.
    pub fn authority(&self) -> String {
        let host = if self.host.contains(':') {
            format!("[{}]", self.host)
        } else {
            self.host.clone()
        };
        if self.port == self.scheme.default_port() {
            host
        } else {
            format!("{host}:{}", self.port)
        }
    }

    /// Resolves a `Location` value against this URL.
    pub fn join(&self, reference: &str) -> Result<Url> {
        let reference = &percent_encode_unsafe(reference);
        if starts_with_ignore_case(reference, "http://")
            || starts_with_ignore_case(reference, "https://")
        {
            return Url::parse(reference);
        }
        check_characters(reference)?;
        if reference
            .split(['/', '?', '#'])
            .next()
            .is_some_and(|first| first.contains(':'))
        {
            return Err(Error::InvalidUrl(
                "only http and https URLs are supported".into(),
            ));
        }
        if let Some(rest) = reference.strip_prefix("//") {
            return Url::parse(&format!("{}://{rest}", self.scheme.as_str()));
        }
        let reference = reference.split('#').next().unwrap_or_default();
        let target = if reference.starts_with('/') {
            normalize_target(reference)
        } else if reference.starts_with('?') {
            let path = self.target.split('?').next().unwrap_or("/");
            format!("{path}{reference}")
        } else if reference.is_empty() {
            self.target.clone()
        } else {
            let path = self.target.split('?').next().unwrap_or("/");
            let directory = &path[..path.rfind('/').map_or(0, |i| i + 1)];
            normalize_target(&format!("{directory}{reference}"))
        };
        Ok(Url {
            target,
            ..self.clone()
        })
    }
}

impl fmt::Display for Url {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{}://{}{}",
            self.scheme.as_str(),
            self.authority(),
            self.target
        )
    }
}

/// Servers sometimes send a `Location` with raw spaces or UTF-8; browsers and URL libraries encode those bytes rather than fail the redirect.
fn percent_encode_unsafe(reference: &str) -> String {
    let mut out = String::with_capacity(reference.len());
    for b in reference.bytes() {
        if b == b' ' || b >= 0x80 {
            out.push_str(&format!("%{b:02X}"));
        } else {
            out.push(char::from(b));
        }
    }
    out
}

fn starts_with_ignore_case(text: &str, prefix: &str) -> bool {
    text.get(..prefix.len())
        .is_some_and(|head| head.eq_ignore_ascii_case(prefix))
}

fn split_scheme(input: &str) -> Result<(Scheme, &str)> {
    for (prefix, scheme) in [("https://", Scheme::Https), ("http://", Scheme::Http)] {
        if starts_with_ignore_case(input, prefix) {
            return Ok((scheme, &input[prefix.len()..]));
        }
    }
    Err(Error::InvalidUrl(
        "only http and https URLs are supported".into(),
    ))
}

fn check_characters(text: &str) -> Result<()> {
    if text.bytes().all(|b| b.is_ascii() && b > b' ' && b != 0x7f) {
        Ok(())
    } else {
        Err(Error::InvalidUrl(
            "URL contains spaces, control or non-ASCII characters".into(),
        ))
    }
}

fn parse_authority(authority: &str, scheme: Scheme) -> Result<(String, u16)> {
    if authority.contains('@') {
        return Err(Error::InvalidUrl("userinfo is not allowed".into()));
    }
    let (host, port_text) = if let Some(bracketed) = authority.strip_prefix('[') {
        let (literal, after) = bracketed
            .split_once(']')
            .ok_or_else(|| Error::InvalidUrl("unterminated IPv6 literal".into()))?;
        literal
            .parse::<Ipv6Addr>()
            .map_err(|_| Error::InvalidUrl("bad IPv6 literal".into()))?;
        let port = match after {
            "" => None,
            _ => Some(
                after
                    .strip_prefix(':')
                    .ok_or_else(|| Error::InvalidUrl("bad authority".into()))?,
            ),
        };
        (literal.to_ascii_lowercase(), port)
    } else {
        let (host, port) = match authority.rsplit_once(':') {
            Some((host, port)) => (host, Some(port)),
            None => (authority, None),
        };
        let valid = !host.is_empty()
            && host
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_'));
        if !valid {
            return Err(Error::InvalidUrl("bad host".into()));
        }
        (host.to_ascii_lowercase(), port)
    };
    let port = match port_text {
        None => scheme.default_port(),
        Some(digits) if !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit()) => digits
            .parse::<u16>()
            .map_err(|_| Error::InvalidUrl("port out of range".into()))?,
        Some(_) => return Err(Error::InvalidUrl("bad port".into())),
    };
    Ok((host, port))
}

fn normalize_target(tail: &str) -> String {
    let tail = tail.split('#').next().unwrap_or_default();
    let (path, query) = match tail.split_once('?') {
        Some((path, query)) => (path, Some(query)),
        None => (tail, None),
    };
    let mut target = remove_dot_segments(path);
    if let Some(query) = query {
        target.push('?');
        target.push_str(query);
    }
    target
}

fn remove_dot_segments(path: &str) -> String {
    let mut stack: Vec<&str> = Vec::new();
    let mut trailing_slash = path.is_empty() || path.ends_with('/');
    for segment in path.split('/').skip(1) {
        match segment {
            "." => trailing_slash = true,
            ".." => {
                stack.pop();
                trailing_slash = true;
            }
            "" => {}
            other => {
                stack.push(other);
                trailing_slash = false;
            }
        }
    }
    let mut out = String::from("/");
    out.push_str(&stack.join("/"));
    if trailing_slash && !stack.is_empty() {
        out.push('/');
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(text: &str) -> Url {
        Url::parse(text).unwrap()
    }

    #[test]
    fn parses_host_port_and_target() {
        let url = parse("HTTPS://Huggingface.CO:8443/a/b?x=1#frag");
        assert_eq!(url.scheme(), Scheme::Https);
        assert_eq!(url.host(), "huggingface.co");
        assert_eq!(url.port(), 8443);
        assert_eq!(url.target(), "/a/b?x=1");
        assert_eq!(url.to_string(), "https://huggingface.co:8443/a/b?x=1");
    }

    #[test]
    fn default_ports_and_empty_path() {
        assert_eq!(parse("https://hf.co").target(), "/");
        assert_eq!(parse("https://hf.co").port(), 443);
        assert_eq!(parse("http://hf.co?q=1").target(), "/?q=1");
        assert_eq!(parse("http://hf.co").authority(), "hf.co");
    }

    #[test]
    fn ipv6_literals_round_trip() {
        let url = parse("http://[::1]:8080/x");
        assert_eq!(url.host(), "::1");
        assert_eq!(url.authority(), "[::1]:8080");
    }

    #[test]
    fn rejects_userinfo_spaces_and_foreign_schemes() {
        for bad in [
            "https://huggingface.co@evil.example/",
            "https://user:pw@huggingface.co/",
            "ftp://huggingface.co/",
            "https://hugging face.co/",
            "https://huggingface.co/a b",
            "https://huggingface.co:/",
            "https://huggingface.co:99999/",
            "https://huggingface.co:80x/",
            "https:///path",
            "https://h\u{e9}.co/",
            "https://hf.co/\r\nX: y",
            "huggingface.co/x",
            "https://[::1/",
        ] {
            assert!(Url::parse(bad).is_err(), "{bad:?} should be rejected");
        }
    }

    #[test]
    fn join_handles_absolute_scheme_relative_and_path_references() {
        let base = parse("https://huggingface.co/org/model/resolve/main/file.bin?download=true");
        assert_eq!(
            base.join("https://cdn.hf.co/x").unwrap().to_string(),
            "https://cdn.hf.co/x"
        );
        assert_eq!(
            base.join("//cdn.hf.co/y").unwrap().to_string(),
            "https://cdn.hf.co/y"
        );
        assert_eq!(
            base.join("/api/z?a=b").unwrap().to_string(),
            "https://huggingface.co/api/z?a=b"
        );
        assert_eq!(
            base.join("other.bin").unwrap().target(),
            "/org/model/resolve/main/other.bin"
        );
        assert_eq!(
            base.join("../up.bin").unwrap().target(),
            "/org/model/resolve/up.bin"
        );
        assert_eq!(
            base.join("?v=2").unwrap().target(),
            "/org/model/resolve/main/file.bin?v=2"
        );
        assert!(base.join("ftp://elsewhere/").is_err());
        assert!(base.join("/bad\tpath").is_err());
    }

    #[test]
    fn join_encodes_spaces_and_utf8_in_a_location() {
        let base = parse("https://huggingface.co/a/b");
        assert_eq!(
            base.join("/x y/\u{e9}.bin").unwrap().target(),
            "/x%20y/%C3%A9.bin"
        );
        assert_eq!(
            base.join("https://cdn.hf.co/\u{e9}?q=a b")
                .unwrap()
                .to_string(),
            "https://cdn.hf.co/%C3%A9?q=a%20b"
        );
        assert!(base.join("https://h\u{e9}.co/").is_err());
    }

    #[test]
    fn dot_segments_cannot_escape_the_root() {
        assert_eq!(parse("http://h/../../a/./b/../c").target(), "/a/c");
        assert_eq!(parse("http://h/a/b/..").target(), "/a/");
    }
}
