//! Resolving and pinning a request's target to public addresses.

use std::net::{IpAddr, SocketAddr, ToSocketAddrs};
use std::time::Duration;

use ureq::http::Uri;
use ureq::unversioned::resolver::{ResolvedSocketAddrs, Resolver};
use ureq::unversioned::transport::{DefaultConnector, NextTimeout};
use ureq::{Agent, Proxy};

use super::config::HttpConfig;
use super::error::HttpError;
use crate::grants::Capabilities;

/// Longest a DNS lookup may take before the request fails.
const LOOKUP_TIMEOUT: Duration = Duration::from_secs(5);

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

/// A checked target: the URL and the addresses to connect to, resolved once (none when the
/// operator's proxy resolves it).
#[derive(Debug)]
pub(crate) struct Target {
    pub(crate) uri: Uri,
    pub(crate) addrs: Vec<SocketAddr>,
    /// A `local_network` grant: http allowed, private addresses allowed, never proxied.
    pub(crate) local: bool,
}

/// Resolves `host`, giving up after [`LOOKUP_TIMEOUT`]: the system resolver has no timeout of
/// its own a caller can set, so the lookup runs on a short-lived thread.
fn resolve(host: &str, port: u16) -> Result<Vec<SocketAddr>, HttpError> {
    if let Ok(ip) = host.parse::<IpAddr>() {
        return Ok(vec![SocketAddr::new(ip, port)]);
    }
    let (tx, rx) = crossbeam_channel::bounded(1);
    let name = host.to_owned();
    std::thread::Builder::new()
        .name("zaun-bot-dns".to_owned())
        .spawn(move || {
            let found = (name.as_str(), port)
                .to_socket_addrs()
                .map(Iterator::collect::<Vec<_>>);
            let _ = tx.send(found);
        })
        .map_err(|e| HttpError::Transport(format!("resolve: {e}")))?;
    match rx.recv_timeout(LOOKUP_TIMEOUT) {
        Ok(found) => found.map_err(|e| HttpError::Transport(format!("resolve: {e}"))),
        Err(_) => Err(HttpError::Timeout),
    }
}

/// Checks `url` against the grants: a `local_network` address (`host:port` exactly, http or
/// https), or else an `https://` host in `network` that resolves to public addresses only.
/// With the operator's proxy (`proxied`) a `network` host is not looked up here: the proxy
/// resolves it.
pub(super) fn target(url: &str, caps: &Capabilities, proxied: bool) -> Result<Target, HttpError> {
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
    if proxied {
        return Ok(Target {
            uri,
            addrs: Vec::new(),
            local: false,
        });
    }
    let addrs = resolve(host, port)?;
    if addrs.is_empty() || addrs.iter().any(|a| !super::addr::is_public(a.ip())) {
        return Err(HttpError::RefusedAddress);
    }
    Ok(Target {
        uri,
        addrs,
        local: false,
    })
}

/// The agent for `t`: pinned to its checked addresses, or through the operator's proxy for
/// `network` hosts (the proxy resolves those itself).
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
