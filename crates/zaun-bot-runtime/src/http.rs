//! Outbound HTTPS for bots (ADR-0019 §2): only to granted hosts, only to public addresses,
//! connecting to the very addresses that were checked, with no redirects.

pub mod addr;
mod stream;

pub use stream::open_stream;

use std::net::{SocketAddr, ToSocketAddrs};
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

/// The checked target: host name and the public addresses it resolves to.
fn target(url: &str, caps: &Capabilities) -> Result<(Uri, Vec<SocketAddr>), HttpError> {
    let uri: Uri = url.parse().map_err(|_| HttpError::InvalidUrl)?;
    let authority = uri.authority().ok_or(HttpError::InvalidUrl)?;
    if uri.scheme_str() != Some("https") || authority.as_str().contains('@') {
        return Err(HttpError::InvalidUrl);
    }
    let host = authority
        .host()
        .trim_start_matches('[')
        .trim_end_matches(']');
    if host.parse::<std::net::IpAddr>().is_ok() || !caps.allows_host(host) {
        return Err(HttpError::NotGranted(host.to_owned()));
    }
    let port = authority.port_u16().unwrap_or(443);
    let addrs: Vec<SocketAddr> = (host, port)
        .to_socket_addrs()
        .map_err(|e| HttpError::Transport(format!("resolve: {e}")))?
        .collect();
    if addrs.is_empty() || addrs.iter().any(|a| !addr::is_public(a.ip())) {
        return Err(HttpError::RefusedAddress);
    }
    Ok((uri, addrs))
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
    let (uri, addrs) = target(&req.url, caps)?;
    let timeout = req.timeout_ms.map_or(config.timeout, |ms| {
        config.timeout.min(Duration::from_millis(u64::from(ms)))
    });
    let proxy = match &config.proxy {
        Some(p) => Some(Proxy::new(p).map_err(|e| HttpError::Transport(format!("proxy: {e}")))?),
        None => None,
    };
    let pinned = proxy.is_none();
    let agent_config = Agent::config_builder()
        .https_only(true)
        .max_redirects(0)
        .http_status_as_error(false)
        .timeout_global(Some(timeout))
        .user_agent("zaun-bot")
        .proxy(proxy)
        .build();
    let agent = if pinned {
        Agent::with_parts(agent_config, DefaultConnector::default(), Pinned(addrs))
    } else {
        Agent::new_with_config(agent_config)
    };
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
}
