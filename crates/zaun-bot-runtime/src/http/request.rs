//! [`fetch`]: one HTTPS request for a bot, with its [`Request`] and [`Response`].

use std::time::Duration;

use ureq::http::{Method, Request as HttpRequest};

use super::config::HttpConfig;
use super::error::HttpError;
use super::target::{agent, target};

use crate::grants::Capabilities;

/// Request headers a bot may not set (and every `Proxy-*` header): they belong to the
/// connection, the operator's proxy or the transfer, not to the bot.
const FORBIDDEN_HEADERS: &[&str] = &[
    "host",
    "connection",
    "content-length",
    "transfer-encoding",
    "upgrade",
    "te",
    "expect",
    "keep-alive",
];

/// Whether a bot may set request header `name`.
fn header_allowed(name: &str) -> bool {
    let name = name.to_ascii_lowercase();
    !FORBIDDEN_HEADERS.contains(&name.as_str()) && !name.starts_with("proxy-")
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

/// The agent and request for `req`, if `caps` grants its host and the host resolves to
/// public addresses; `timeouts` sets the agent's timeouts.
pub(super) fn prepare(
    config: &HttpConfig,
    caps: &Capabilities,
    req: Request,
    timeouts: impl FnOnce(
        ureq::config::ConfigBuilder<ureq::typestate::AgentScope>,
    ) -> ureq::config::ConfigBuilder<ureq::typestate::AgentScope>,
) -> Result<(ureq::Agent, HttpRequest<Vec<u8>>), HttpError> {
    let t = target(&req.url, caps, config.proxy.is_some())?;
    let agent = agent(config, &t, timeouts)?;
    let method = Method::from_bytes(req.method.as_bytes()).map_err(|_| HttpError::InvalidUrl)?;
    let mut builder = HttpRequest::builder().method(method).uri(t.uri);
    for (name, value) in &req.headers {
        if header_allowed(name) {
            builder = builder.header(name, value);
        }
    }
    let request = builder
        .body(req.body.unwrap_or_default())
        .map_err(|_| HttpError::InvalidUrl)?;
    Ok((agent, request))
}

/// A response's headers as text pairs.
pub(super) fn headers<B>(response: &ureq::http::Response<B>) -> Vec<(String, String)> {
    response
        .headers()
        .iter()
        .map(|(k, v)| {
            (
                k.as_str().to_owned(),
                String::from_utf8_lossy(v.as_bytes()).into_owned(),
            )
        })
        .collect()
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
    let timeout = req.timeout_ms.map_or(config.timeout, |ms| {
        config.timeout.min(Duration::from_millis(u64::from(ms)))
    });
    let (agent, request) = prepare(config, caps, req, |b| b.timeout_global(Some(timeout)))?;
    let response = agent.run(request).map_err(map_error)?;
    let status = response.status().as_u16();
    let headers = headers(&response);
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

pub(super) fn map_error(e: ureq::Error) -> HttpError {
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
    fn a_proxied_name_is_not_looked_up_here() {
        let c = caps(&["*.invalid", "localhost"]);
        // Without a proxy the name is resolved (and fails); through the proxy it is not.
        assert!(target("https://nowhere.invalid/", &c, false).is_err());
        let t = target("https://nowhere.invalid/", &c, true).unwrap();
        assert!(t.addrs.is_empty());
        assert!(!t.local);
        // The grant and the scheme are still checked.
        assert!(matches!(
            target("https://evil.test/", &c, true),
            Err(HttpError::NotGranted(_))
        ));
        assert_eq!(
            target("http://nowhere.invalid/", &c, true).unwrap_err(),
            HttpError::InvalidUrl
        );
    }

    #[test]
    fn connection_and_proxy_headers_are_dropped() {
        for name in [
            "Host",
            "Proxy-Authorization",
            "proxy-connection",
            "Proxy-Anything",
            "TE",
            "Expect",
            "Transfer-Encoding",
            "Connection",
        ] {
            assert!(!header_allowed(name), "{name}");
        }
        for name in ["Accept", "Authorization", "Content-Type", "User-Agent"] {
            assert!(header_allowed(name), "{name}");
        }
    }

    #[test]
    fn refuses_before_any_network_use() {
        let c = caps(&["localhost", "*.example.org"]);
        assert_eq!(
            target("http://api.example.org/", &c, false).unwrap_err(),
            HttpError::InvalidUrl
        );
        assert_eq!(
            target("https://u:p@api.example.org/", &c, false).unwrap_err(),
            HttpError::InvalidUrl
        );
        assert_eq!(
            target("not a url", &c, false).unwrap_err(),
            HttpError::InvalidUrl
        );
        assert!(matches!(
            target("https://evil.test/", &c, false),
            Err(HttpError::NotGranted(_))
        ));
        assert!(matches!(
            target("https://127.0.0.1/", &c, false),
            Err(HttpError::NotGranted(_))
        ));
        assert!(matches!(
            target("https://[::1]/", &c, false),
            Err(HttpError::NotGranted(_))
        ));
        // A granted name that resolves to loopback is refused after resolution.
        assert_eq!(
            target("https://localhost/", &c, false).unwrap_err(),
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
            let t = target(url, &c, false).unwrap();
            assert!(t.local, "{url}");
            assert!(t.addrs.iter().all(|a| a.ip().is_loopback()), "{url}");
        }
        // Another port, or http anywhere else, is refused before any connection.
        assert_eq!(
            target("http://127.0.0.1:8788/", &c, false).unwrap_err(),
            HttpError::InvalidUrl
        );
        assert_eq!(
            target("http://127.0.0.1/", &c, false).unwrap_err(),
            HttpError::InvalidUrl
        );
        assert!(matches!(
            target("https://127.0.0.1:8788/", &c, false),
            Err(HttpError::NotGranted(_))
        ));
        assert_eq!(
            target("ftp://127.0.0.1:8787/", &c, false).unwrap_err(),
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

    fn get(port: u16, timeout_ms: Option<u32>) -> Request {
        Request {
            method: "GET".into(),
            url: format!("http://127.0.0.1:{port}/search?q=song"),
            headers: Vec::new(),
            body: None,
            timeout_ms,
        }
    }

    #[test]
    fn the_operator_timeout_is_the_ceiling_for_a_slow_server() {
        let delay = Duration::from_millis(600);
        // Within the operator's ceiling a slow answer arrives.
        let (port, server) = super::super::slow::serve(1, delay, b"found");
        let raised = HttpConfig {
            timeout: Duration::from_secs(5),
            ..HttpConfig::default()
        };
        let c = local(&[&format!("127.0.0.1:{port}")]);
        let r = fetch(&raised, &c, get(port, None)).unwrap();
        assert_eq!((r.status, r.body.as_slice()), (200, &b"found"[..]));
        server.join().unwrap();

        // Past it the request times out, whatever longer timeout the bot asks for.
        let (port, server) = super::super::slow::serve(2, delay, b"found");
        let low = HttpConfig {
            timeout: Duration::from_millis(200),
            ..HttpConfig::default()
        };
        let c = local(&[&format!("127.0.0.1:{port}")]);
        assert_eq!(fetch(&low, &c, get(port, None)), Err(HttpError::Timeout));
        assert_eq!(
            fetch(&low, &c, get(port, Some(60_000))),
            Err(HttpError::Timeout)
        );
        server.join().unwrap();

        // A bot may still ask for less than a raised ceiling.
        let (port, server) = super::super::slow::serve(1, delay, b"found");
        let c = local(&[&format!("127.0.0.1:{port}")]);
        assert_eq!(
            fetch(&raised, &c, get(port, Some(200))),
            Err(HttpError::Timeout)
        );
        server.join().unwrap();
    }

    #[test]
    fn the_default_ceiling_is_still_ten_seconds() {
        let d = HttpConfig::default();
        assert_eq!(d.timeout, Duration::from_secs(10));
        assert_eq!(d.open_timeout, Duration::from_secs(10));
    }
}
