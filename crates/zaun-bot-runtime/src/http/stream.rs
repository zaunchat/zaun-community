//! A streamed `GET` for audio (ADR-0020): the same grant and address checks as
//! [`fetch`](super::fetch), but the body is read as it arrives, up to a byte cap, so a song
//! plays while it downloads.

use std::io::Read;

use super::request::map_error;
use super::target::target;
use super::{HttpConfig, HttpError, agent};
use crate::grants::Capabilities;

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
    let t = target(url, caps, config.proxy.is_some())?;
    // Connecting and the response headers; the body then flows at its pace.
    let agent = agent(config, &t, |b| {
        b.timeout_connect(Some(config.open_timeout))
            .timeout_recv_response(Some(config.open_timeout))
    })?;
    let response = agent.get(t.uri.to_string()).call().map_err(map_error)?;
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
