//! Outbound HTTPS for bots (ADR-0019 §2): only to granted hosts, only to public addresses,
//! connecting to the very addresses that were checked, with no redirects.

pub mod addr;
mod range;
mod stream;

pub use range::{HttpSource, http_source};
pub use stream::open_stream;

use std::net::{IpAddr, SocketAddr, ToSocketAddrs};
use std::time::Duration;

use ureq::http::{Method, Request as HttpRequest, Uri};
use ureq::unversioned::resolver::{ResolvedSocketAddrs, Resolver};
use ureq::unversioned::transport::{DefaultConnector, NextTimeout};
use ureq::{Agent, Proxy};

use crate::grants::Capabilities;

/// Request headers a bot may not set.
const FORBIDDEN_HEADERS: &[&str] = &[
    "host",
    "connection",
    "content-length",
    "transfer-encoding",
    "proxy-authorization",
    "upgrade",
];

/// Operator settings for bot requests.
#[derive(Debug, Clone)]
pub struct HttpConfig {
    /// Route requests through this proxy (`socks5h://…`, `http://…`). The target name is
    /// still resolved and checked locally first.
    pub proxy: Option<String>,
    /// Longest a request may take.
    pub timeout: Duration,
    /// Largest response body, bytes.
    pub body_max: u64,
}

impl Default for HttpConfig {
    fn default() -> Self {
        Self {
            proxy: None,
            timeout: Duration::from_secs(10),
            body_max: 4 << 20,
        }
    }
}

/// A bot's request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Request {
    /// `GET`, `POST`, ….
    pub method: String,
    /// An `https://` URL.
    pub url: String,
    /// Header name and value pairs.
    pub headers: Vec<(String, String)>,
    /// The body.
    pub body: Option<Vec<u8>>,
    /// A shorter timeout than the operator's, ms.
    pub timeout_ms: Option<u32>,
}

/// The answer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Response {
    /// HTTP status (redirects are returned, never followed).
    pub status: u16,
    /// Response headers.
    pub headers: Vec<(String, String)>,
    /// The body, at most `body_max` bytes.
    pub body: Vec<u8>,
}

/// Why a request was not made or failed.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum HttpError {
    /// The host is not in the bot's grant.
    #[error("host {0} is not granted")]
    NotGranted(String),
    /// The name resolved to a non-public address.
    #[error("refused address")]
    RefusedAddress,
    /// Not an `https://` URL, or malformed.
    #[error("invalid url")]
    InvalidUrl,
    /// Took too long.
    #[error("timeout")]
    Timeout,
    /// The body exceeded the limit.
    #[error("response too large")]
    TooLarge,
    /// Anything else (TLS, connection, protocol).
    #[error("transport: {0}")]
    Transport(String),
}

/// Answers every lookup with the addresses that were checked.
#[derive(Debug)]
struct Pinned(Vec<SocketAddr>);

impl Resolver for Pinned {
    fn resolve(
        &self,
        _: &Uri,
        _: &ureq::config::Config,
        _: NextTimeout,
    ) -> Result<ResolvedSocketAddrs, ureq::Error> {
        let mut out = self.empty();
        for a in &self.0 {
            if out.try_push(*a).is_err() {
                break;
            }
        }
        if out.is_empty() {
            Err(ureq::Error::HostNotFound)
        } else {
            Ok(out)
        }
    }
}

/// A checked target: the URL and the addresses to connect to, resolved once.
#[derive(Debug)]
pub(crate) struct Target {
    pub(crate) uri: Uri,
    pub(crate) addrs: Vec<SocketAddr>,
    /// A `local_network` grant: http allowed, private addresses allowed, never proxied.
    pub(crate) local: bool,
}

fn resolve(host: &str, port: u16) -> Result<Vec<SocketAddr>, HttpError> {
    if let Ok(ip) = host.parse::<IpAddr>() {
        return Ok(vec![SocketAddr::new(ip, port)]);
    }
    Ok((host, port)
        .to_socket_addrs()
        .map_err(|e| HttpError::Transport(format!("resolve: {e}")))?
        .collect())
}

/// Checks `url` against the grants: a `local_network` address (`host:port` exactly, http or
/// https), or else an `https://` host in `network` that resolves to public addresses only.
fn target(url: &str, caps: &Capabilities) -> Result<Target, HttpError> {
    let uri: Uri = url.parse().map_err(|_| HttpError::InvalidUrl)?;
    let authority = uri.authority().ok_or(HttpError::InvalidUrl)?;
    if authority.as_str().contains('@') {
        return Err(HttpError::InvalidUrl);
    }
    let default_port = match uri.scheme_str() {
        Some("https") => 443,
        Some("http") => 80,
        _ => return Err(HttpError::InvalidUrl),
    };
    let port = authority.port_u16().unwrap_or(default_port);
    let lower = authority.host().to_ascii_lowercase();
    let host = lower.trim_start_matches('[').trim_end_matches(']');
    let local = if host.contains(':') {
        format!("[{host}]:{port}")
    } else {
        format!("{host}:{port}")
    };
    if caps.allows_local(&local) {
        let addrs = resolve(host, port)?;
        if addrs.is_empty() {
            return Err(HttpError::Transport("resolve: no address".to_owned()));
        }
        return Ok(Target {
            uri,
            addrs,
            local: true,
        });
    }
    if default_port != 443 {
        return Err(HttpError::InvalidUrl);
    }
    if host.parse::<IpAddr>().is_ok() || !caps.allows_host(host) {
        return Err(HttpError::NotGranted(host.to_owned()));
    }
    let addrs = resolve(host, port)?;
    if addrs.is_empty() || addrs.iter().any(|a| !addr::is_public(a.ip())) {
        return Err(HttpError::RefusedAddress);
    }
    Ok(Target {
        uri,
        addrs,
        local: false,
    })
}

/// The agent for `t`: pinned to its checked addresses, through the operator's proxy only for
/// `network` hosts (the proxy resolves those itself, after the local check).
pub(crate) fn agent(
    config: &HttpConfig,
    t: &Target,
    build: impl FnOnce(
        ureq::config::ConfigBuilder<ureq::typestate::AgentScope>,
    ) -> ureq::config::ConfigBuilder<ureq::typestate::AgentScope>,
) -> Result<Agent, HttpError> {
    let proxy = match (&config.proxy, t.local) {
        (Some(p), false) => {
            Some(Proxy::new(p).map_err(|e| HttpError::Transport(format!("proxy: {e}")))?)
        }
        _ => None,
    };
    let pinned = proxy.is_none();
    let agent_config = build(
        Agent::config_builder()
            .https_only(!t.local)
            .max_redirects(0)
            .http_status_as_error(false)
            .user_agent("zaun-bot")
            .proxy(proxy),
    )
    .build();
    Ok(if pinned {
        Agent::with_parts(
            agent_config,
            DefaultConnector::default(),
            Pinned(t.addrs.clone()),
        )
    } else {
        Agent::new_with_config(agent_config)
    })
}

/// Makes the request if `caps` grants its host and the host resolves to public addresses.
///
/// # Errors
/// [`HttpError`].
pub fn fetch(
    config: &HttpConfig,
    caps: &Capabilities,
    req: Request,
) -> Result<Response, HttpError> {
    let t = target(&req.url, caps)?;
    let timeout = req.timeout_ms.map_or(config.timeout, |ms| {
        config.timeout.min(Duration::from_millis(u64::from(ms)))
    });
    let agent = agent(config, &t, |b| b.timeout_global(Some(timeout)))?;
    let uri = t.uri;
    let method = Method::from_bytes(req.method.as_bytes()).map_err(|_| HttpError::InvalidUrl)?;
    let mut builder = HttpRequest::builder().method(method).uri(uri);
    for (name, value) in &req.headers {
        if !FORBIDDEN_HEADERS.contains(&name.to_ascii_lowercase().as_str()) {
            builder = builder.header(name, value);
        }
    }
    let request = builder
        .body(req.body.unwrap_or_default())
        .map_err(|_| HttpError::InvalidUrl)?;
    let response = agent.run(request).map_err(map_error)?;
    let status = response.status().as_u16();
    let headers = response
        .headers()
        .iter()
        .map(|(k, v)| {
            (
                k.as_str().to_owned(),
                String::from_utf8_lossy(v.as_bytes()).into_owned(),
            )
        })
        .collect();
    let body = response
        .into_body()
        .with_config()
        .limit(config.body_max)
        .read_to_vec()
        .map_err(map_error)?;
    Ok(Response {
        status,
        headers,
        body,
    })
}

fn map_error(e: ureq::Error) -> HttpError {
    match e {
        ureq::Error::Timeout(_) => HttpError::Timeout,
        ureq::Error::BodyExceedsLimit(_) => HttpError::TooLarge,
        ureq::Error::BadUri(_) | ureq::Error::RequireHttpsOnly(_) => HttpError::InvalidUrl,
        other => HttpError::Transport(other.to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn caps(net: &[&str]) -> Capabilities {
        Capabilities {
            network: net.iter().map(|s| (*s).to_owned()).collect(),
            ..Capabilities::default()
        }
    }

    #[test]
    fn refuses_before_any_network_use() {
        let c = caps(&["localhost", "*.example.org"]);
        assert_eq!(
            target("http://api.example.org/", &c).unwrap_err(),
            HttpError::InvalidUrl
        );
        assert_eq!(
            target("https://u:p@api.example.org/", &c).unwrap_err(),
            HttpError::InvalidUrl
        );
        assert_eq!(target("not a url", &c).unwrap_err(), HttpError::InvalidUrl);
        assert!(matches!(
            target("https://evil.test/", &c),
            Err(HttpError::NotGranted(_))
        ));
        assert!(matches!(
            target("https://127.0.0.1/", &c),
            Err(HttpError::NotGranted(_))
        ));
        assert!(matches!(
            target("https://[::1]/", &c),
            Err(HttpError::NotGranted(_))
        ));
        // A granted name that resolves to loopback is refused after resolution.
        assert_eq!(
            target("https://localhost/", &c).unwrap_err(),
            HttpError::RefusedAddress
        );
    }

    fn local(addrs: &[&str]) -> Capabilities {
        Capabilities {
            local_network: addrs.iter().map(|s| (*s).to_owned()).collect(),
            ..Capabilities::default()
        }
    }

    #[test]
    fn local_network_addresses_match_host_and_port_exactly() {
        let c = local(&["127.0.0.1:8787", "[::1]:80", "localhost:9000"]);
        for url in [
            "http://127.0.0.1:8787/resolve?q=x",
            "https://127.0.0.1:8787/",
            "http://[::1]/a",
            "http://LOCALHOST:9000/",
        ] {
            let t = target(url, &c).unwrap();
            assert!(t.local, "{url}");
            assert!(t.addrs.iter().all(|a| a.ip().is_loopback()), "{url}");
        }
        // Another port, or http anywhere else, is refused before any connection.
        assert_eq!(
            target("http://127.0.0.1:8788/", &c).unwrap_err(),
            HttpError::InvalidUrl
        );
        assert_eq!(
            target("http://127.0.0.1/", &c).unwrap_err(),
            HttpError::InvalidUrl
        );
        assert!(matches!(
            target("https://127.0.0.1:8788/", &c),
            Err(HttpError::NotGranted(_))
        ));
        assert_eq!(
            target("ftp://127.0.0.1:8787/", &c).unwrap_err(),
            HttpError::InvalidUrl
        );
    }

    #[test]
    fn a_local_server_answers_over_plain_http_and_skips_the_proxy() {
        use std::io::{Read, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let server = std::thread::spawn(move || {
            let (mut s, _) = listener.accept().unwrap();
            let mut buf = [0u8; 1024];
            let n = s.read(&mut buf).unwrap();
            let head = String::from_utf8_lossy(&buf[..n]).into_owned();
            s.write_all(b"HTTP/1.1 200 OK\r\ncontent-length: 2\r\nconnection: close\r\n\r\nok")
                .unwrap();
            head
        });
        let config = HttpConfig {
            // Never used for a local address.
            proxy: Some("socks5h://127.0.0.1:1".to_owned()),
            ..HttpConfig::default()
        };
        let c = local(&[&format!("127.0.0.1:{port}")]);
        let r = fetch(
            &config,
            &c,
            Request {
                method: "GET".into(),
                url: format!("http://127.0.0.1:{port}/resolve?q=song"),
                headers: Vec::new(),
                body: None,
                timeout_ms: Some(3_000),
            },
        )
        .unwrap();
        assert_eq!((r.status, r.body.as_slice()), (200, &b"ok"[..]));
        assert!(server.join().unwrap().starts_with("GET /resolve?q=song"));
    }
}
