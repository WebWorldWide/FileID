use crate::error::{Error, Result};
use crate::url::{Scheme, Url};
use std::net::IpAddr;

/// Standard base64 with padding, for the `Proxy-Authorization` value.
fn base64(bytes: &[u8]) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let n = chunk
            .iter()
            .enumerate()
            .fold(0u32, |n, (i, b)| n | u32::from(*b) << (16 - 8 * i));
        for k in 0..4 {
            out.push(if k <= chunk.len() {
                char::from(ALPHABET[(n >> (18 - 6 * k)) as usize & 63])
            } else {
                '='
            });
        }
    }
    out
}

/// An HTTP proxy used through `CONNECT` for https targets and in absolute form for http targets.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ProxyTarget {
    pub host: String,
    pub port: u16,
    pub authorization: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum BypassRule {
    Everything,
    Domain(String),
    Address(IpAddr),
    Network(IpAddr, u8),
}

/// Which proxy, if any, each request goes through. The default is no proxy.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ProxyConfig {
    http: Option<ProxyTarget>,
    https: Option<ProxyTarget>,
    bypass: Vec<BypassRule>,
}

impl ProxyConfig {
    pub fn none() -> Self {
        Self::default()
    }

    /// Reads `HTTP_PROXY`, `HTTPS_PROXY`, `ALL_PROXY` and `NO_PROXY` (either case) from the process environment.
    pub fn from_env() -> Result<Self> {
        Self::from_lookup(|name| std::env::var(name).ok())
    }

    pub fn from_lookup(lookup: impl Fn(&str) -> Option<String>) -> Result<Self> {
        let first = |names: [&str; 2]| {
            names
                .into_iter()
                .find_map(|n| lookup(n).filter(|v| !v.trim().is_empty()))
        };
        let all = first(["ALL_PROXY", "all_proxy"]);
        let pick = |specific: Option<String>| {
            specific
                .or_else(|| all.clone())
                .map(|v| parse_proxy(&v))
                .transpose()
        };
        Ok(Self {
            http: pick(first(["HTTP_PROXY", "http_proxy"]))?,
            https: pick(first(["HTTPS_PROXY", "https_proxy"]))?,
            bypass: first(["NO_PROXY", "no_proxy"])
                .map(|v| parse_bypass(&v))
                .unwrap_or_default(),
        })
    }

    /// One proxy for both schemes, with an optional comma-separated bypass list in `NO_PROXY` syntax.
    pub fn all(proxy_url: &str, bypass: Option<&str>) -> Result<Self> {
        let target = parse_proxy(proxy_url)?;
        Ok(Self {
            http: Some(target.clone()),
            https: Some(target),
            bypass: bypass.map(parse_bypass).unwrap_or_default(),
        })
    }

    pub(crate) fn for_url(&self, url: &Url) -> Option<&ProxyTarget> {
        let target = match url.scheme() {
            Scheme::Http => self.http.as_ref(),
            Scheme::Https => self.https.as_ref(),
        }?;
        (!self.bypass.iter().any(|rule| rule.matches(url.host()))).then_some(target)
    }
}

impl BypassRule {
    fn matches(&self, host: &str) -> bool {
        match self {
            BypassRule::Everything => true,
            BypassRule::Domain(domain) => {
                host == domain
                    || host
                        .strip_suffix(domain.as_str())
                        .is_some_and(|rest| rest.ends_with('.'))
            }
            BypassRule::Address(ip) => host.parse::<IpAddr>().is_ok_and(|h| h == *ip),
            BypassRule::Network(network, bits) => host
                .parse::<IpAddr>()
                .is_ok_and(|h| in_network(h, *network, *bits)),
        }
    }
}

fn in_network(host: IpAddr, network: IpAddr, bits: u8) -> bool {
    match (host, network) {
        (IpAddr::V4(h), IpAddr::V4(n)) => prefix_matches(
            u128::from(u32::from(h)),
            u128::from(u32::from(n)),
            bits.min(32),
            32,
        ),
        (IpAddr::V6(h), IpAddr::V6(n)) => {
            prefix_matches(u128::from(h), u128::from(n), bits.min(128), 128)
        }
        _ => false,
    }
}

fn prefix_matches(a: u128, b: u128, bits: u8, width: u32) -> bool {
    let shift = width - u32::from(bits);
    shift >= 128 || (a >> shift) == (b >> shift)
}

fn parse_bypass(list: &str) -> Vec<BypassRule> {
    list.split(',')
        .map(str::trim)
        .filter(|entry| !entry.is_empty())
        .map(|entry| {
            if entry == "*" {
                return BypassRule::Everything;
            }
            if let Some((network, bits)) = entry.split_once('/')
                && let (Ok(network), Ok(bits)) = (network.parse::<IpAddr>(), bits.parse::<u8>())
            {
                return BypassRule::Network(network, bits);
            }
            if let Ok(ip) = entry.trim_matches(['[', ']']).parse::<IpAddr>() {
                return BypassRule::Address(ip);
            }
            let without_port = match entry.rsplit_once(':') {
                Some((host, port))
                    if port.bytes().all(|b| b.is_ascii_digit()) && !host.contains(':') =>
                {
                    host
                }
                _ => entry,
            };
            BypassRule::Domain(
                without_port
                    .trim_start_matches("*.")
                    .trim_start_matches('.')
                    .to_ascii_lowercase(),
            )
        })
        .collect()
}

fn parse_proxy(text: &str) -> Result<ProxyTarget> {
    let text = text.trim();
    let rest = match text.split_once("://") {
        Some((scheme, rest)) if scheme.eq_ignore_ascii_case("http") => rest,
        Some((scheme, _)) => {
            return Err(Error::Proxy(format!(
                "unsupported proxy scheme '{scheme}'; only http proxies are supported"
            )));
        }
        None => text,
    };
    let authority = rest.split(['/', '?', '#']).next().unwrap_or_default();
    let (userinfo, hostport) = match authority.rsplit_once('@') {
        Some((userinfo, hostport)) => (Some(userinfo), hostport),
        None => (None, authority),
    };
    let url = Url::parse(&format!("http://{hostport}"))
        .map_err(|_| Error::Proxy("proxy address is not valid".into()))?;
    let authorization = userinfo.map(|info| {
        let (user, password) = info.split_once(':').unwrap_or((info, ""));
        let credentials = format!("{}:{}", percent_decode(user), percent_decode(password));
        format!("Basic {}", base64(credentials.as_bytes()))
    });
    Ok(ProxyTarget {
        host: url.host().to_string(),
        port: url.port(),
        authorization,
    })
}

fn percent_decode(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        let decoded = (bytes[i] == b'%')
            .then(|| bytes.get(i + 1..i + 3))
            .flatten()
            .and_then(|hex| std::str::from_utf8(hex).ok())
            .and_then(|hex| u8::from_str_radix(hex, 16).ok());
        match decoded {
            Some(byte) => {
                out.push(byte);
                i += 3;
            }
            None => {
                out.push(bytes[i]);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn config(pairs: &[(&str, &str)]) -> ProxyConfig {
        ProxyConfig::from_lookup(|name| {
            pairs
                .iter()
                .find(|(k, _)| *k == name)
                .map(|(_, v)| v.to_string())
        })
        .unwrap()
    }

    fn url(text: &str) -> Url {
        Url::parse(text).unwrap()
    }

    #[test]
    fn scheme_specific_variables_win_over_all_proxy() {
        let c = config(&[
            ("HTTPS_PROXY", "http://secure.proxy:3128"),
            ("ALL_PROXY", "http://fallback.proxy:8080"),
        ]);
        assert_eq!(
            c.for_url(&url("https://huggingface.co/")).unwrap().host,
            "secure.proxy"
        );
        assert_eq!(
            c.for_url(&url("http://example.com/")).unwrap().host,
            "fallback.proxy"
        );
        assert_eq!(c.for_url(&url("http://example.com/")).unwrap().port, 8080);
    }

    #[test]
    fn lowercase_variables_and_bare_host_port_are_accepted() {
        let c = config(&[("https_proxy", "proxy.local:3128")]);
        let target = c.for_url(&url("https://huggingface.co/")).unwrap();
        assert_eq!((target.host.as_str(), target.port), ("proxy.local", 3128));
        assert!(c.for_url(&url("http://huggingface.co/")).is_none());
    }

    #[test]
    fn empty_values_mean_no_proxy() {
        assert!(
            config(&[("HTTPS_PROXY", "  ")])
                .for_url(&url("https://hf.co/"))
                .is_none()
        );
    }

    #[test]
    fn base64_matches_rfc_4648() {
        for (plain, coded) in [
            ("", ""),
            ("f", "Zg=="),
            ("fo", "Zm8="),
            ("foo", "Zm9v"),
            ("foob", "Zm9vYg=="),
            ("fooba", "Zm9vYmE="),
            ("foobar", "Zm9vYmFy"),
        ] {
            assert_eq!(base64(plain.as_bytes()), coded);
        }
    }

    #[test]
    fn credentials_become_a_basic_authorization_value() {
        let c = config(&[("HTTPS_PROXY", "http://user%40corp:p%3Ass@proxy:80")]);
        let target = c.for_url(&url("https://hf.co/")).unwrap();
        assert_eq!(
            target.authorization.as_deref(),
            Some("Basic dXNlckBjb3JwOnA6c3M=")
        );
    }

    #[test]
    fn unsupported_proxy_schemes_are_an_error_not_a_silent_direct_connection() {
        for scheme in ["socks5", "https", "socks5h"] {
            let result = ProxyConfig::from_lookup(|n| {
                (n == "HTTPS_PROXY").then(|| format!("{scheme}://proxy:1080"))
            });
            assert!(matches!(result, Err(Error::Proxy(_))), "{scheme}");
        }
    }

    #[test]
    fn no_proxy_matches_domains_suffixes_addresses_and_networks() {
        let c = config(&[
            ("ALL_PROXY", "http://proxy:3128"),
            (
                "NO_PROXY",
                "internal.example, .corp.test, 10.1.2.3, 192.168.0.0/16, fd00::/8, *.lan:8080",
            ),
        ]);
        for bypassed in [
            "https://internal.example/",
            "https://a.internal.example/",
            "https://x.corp.test/",
            "https://corp.test/",
            "https://10.1.2.3/",
            "https://192.168.50.9/",
            "https://[fd12::1]/",
            "https://printer.lan/",
        ] {
            assert!(c.for_url(&url(bypassed)).is_none(), "{bypassed}");
        }
        for proxied in [
            "https://huggingface.co/",
            "https://notinternal.example/",
            "https://10.1.2.4/",
            "https://192.169.0.1/",
        ] {
            assert!(c.for_url(&url(proxied)).is_some(), "{proxied}");
        }
    }

    #[test]
    fn wildcard_bypasses_everything() {
        let c = config(&[("ALL_PROXY", "http://proxy:3128"), ("NO_PROXY", "*")]);
        assert!(c.for_url(&url("https://huggingface.co/")).is_none());
    }
}
