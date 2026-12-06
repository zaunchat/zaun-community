//! A streamed `GET` for audio (ADR-0020): the same grant and address checks as
//! [`fetch`](super::fetch), but the body is read as it arrives, up to a byte cap, so a song
//! plays while it downloads.

use std::io::Read;
use std::time::Duration;

use super::request::map_error;
use super::target::target;
use super::{HttpConfig, HttpError, agent};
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
    let t = target(url, caps, config.proxy.is_some())?;
    let agent = agent(config, &t, |b| {
        b.timeout_connect(Some(OPEN_TIMEOUT))
            .timeout_recv_response(Some(OPEN_TIMEOUT))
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
