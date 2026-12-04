//! The `zaun-host bot` side of the control socket.

use std::io::{BufRead, BufReader, ErrorKind, Read, Write};
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::time::Duration;

use serde_json::Value;

use super::{BotRequest, MAX_LINE};
use crate::error::HostError;

/// How long the host may take to answer (an install verifies and compiles a package).
const ANSWER_TIMEOUT: Duration = Duration::from_secs(120);

/// How long a request that may download from a registry or a URL may take: a package
/// download may take 600 seconds for each of up to four requests of a redirect chain, after
/// the catalogs (`zaun-registry` download rules).
const DOWNLOAD_TIMEOUT: Duration = Duration::from_secs(45 * 60);

/// The wait for `request`'s answer.
fn timeout(request: &BotRequest) -> Duration {
    match request {
        BotRequest::Inspect { .. }
        | BotRequest::Install { .. }
        | BotRequest::Update { .. }
        | BotRequest::Search { .. } => DOWNLOAD_TIMEOUT,
        _ => ANSWER_TIMEOUT,
    }
}

/// Sends `request` to the host listening on `socket` and returns its answer.
///
/// # Errors
/// [`HostError::Invalid`] when no host is running; [`HostError::Io`] for socket failures or
/// an answer that is not JSON.
pub fn request(socket: &Path, request: &BotRequest) -> Result<Value, HostError> {
    let io = |source| HostError::Io {
        path: socket.to_owned(),
        source,
    };
    let stream = UnixStream::connect(socket).map_err(|e| match e.kind() {
        ErrorKind::NotFound | ErrorKind::ConnectionRefused => {
            HostError::Invalid("zaun-host is not running here (no control socket)")
        }
        _ => io(e),
    })?;
    stream
        .set_read_timeout(Some(timeout(request)))
        .map_err(io)?;
    let mut line = serde_json::to_string(request).map_err(|e| io(e.into()))?;
    line.push('\n');
    (&stream).write_all(line.as_bytes()).map_err(io)?;
    let mut answer = String::new();
    BufReader::new((&stream).take(MAX_LINE))
        .read_line(&mut answer)
        .map_err(io)?;
    serde_json::from_str(answer.trim_end()).map_err(|e| io(e.into()))
}
