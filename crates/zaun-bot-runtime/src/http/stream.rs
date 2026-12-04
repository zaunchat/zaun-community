//! A streamed `GET` for audio (ADR-0020): the same grant and address checks as
//! [`fetch`](super::fetch), but the body is read as it arrives, up to a byte cap, so a song
//! plays while it downloads.

use std::io::Read;
use std::time::Duration;

use ureq::unversioned::transport::DefaultConnector;
use ureq::{Agent, Proxy};

use super::{HttpConfig, HttpError, Pinned, map_error, target};
use crate::grants::Capabilities;

/// How long connecting and the response headers may take; the body then flows at its pace.
const OPEN_TIMEOUT: Duration = Duration::from_secs(10);

/// Opens `url` for reading if `caps` grants its host and it resolves to public addresses.
/// The reader stops with an error past `max_bytes`.
///
/// # Errors
/// [`HttpError`]; a status other than 2xx is [`HttpError::Transport`].
pub fn open_stream(
    config: &HttpConfig,
    caps: &Capabilities,
    url: &str,
    max_bytes: u64,
) -> Result<Box<dyn Read + Send>, HttpError> {
    let (uri, addrs) = target(url, caps)?;
    let proxy = match &config.proxy {
        Some(p) => Some(Proxy::new(p).map_err(|e| HttpError::Transport(format!("proxy: {e}")))?),
        None => None,
    };
    let pinned = proxy.is_none();
    let agent_config = Agent::config_builder()
        .https_only(true)
        .max_redirects(0)
        .http_status_as_error(false)
        .timeout_connect(Some(OPEN_TIMEOUT))
        .timeout_recv_response(Some(OPEN_TIMEOUT))
        .user_agent("zaun-bot")
        .proxy(proxy)
        .build();
    let agent = if pinned {
        Agent::with_parts(agent_config, DefaultConnector::default(), Pinned(addrs))
    } else {
        Agent::new_with_config(agent_config)
    };
    let response = agent.get(uri.to_string()).call().map_err(map_error)?;
    let status = response.status().as_u16();
    if !(200..300).contains(&status) {
        return Err(HttpError::Transport(format!("status {status}")));
    }
    let reader = response
        .into_body()
        .into_with_config()
        .limit(max_bytes)
        .reader();
    Ok(Box::new(reader))
}
