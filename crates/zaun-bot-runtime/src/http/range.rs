//! A file fetched by ranges, for audio the host plays and seeks in (ADR-0020): the URL is
//! checked and resolved once, every request goes to those addresses, and all of them
//! together read at most the track's byte cap.

use std::io::Read;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use super::request::map_error;
use super::target::target;
use super::{HttpConfig, HttpError, Target, agent};
use crate::grants::Capabilities;

/// A checked URL that can be read from any offset the server allows.
#[derive(Debug)]
pub struct HttpSource {
    config: HttpConfig,
    target: Target,
    /// Bytes still allowed, over every request.
    budget: Arc<AtomicU64>,
    len: Option<u64>,
    ranges: bool,
}

/// Checks `url` against the grants (as [`fetch`](super::fetch)) without fetching it.
///
/// # Errors
/// [`HttpError`] for a URL the bot may not fetch.
pub fn http_source(
    config: &HttpConfig,
    caps: &Capabilities,
    url: &str,
    max_bytes: u64,
) -> Result<HttpSource, HttpError> {
    Ok(HttpSource {
        config: config.clone(),
        target: target(url, caps, config.proxy.is_some())?,
        budget: Arc::new(AtomicU64::new(max_bytes)),
        len: None,
        ranges: false,
    })
}

/// Counts what is read against the shared budget, failing past it.
struct Budgeted<R> {
    r: R,
    budget: Arc<AtomicU64>,
}

impl<R: Read> Read for Budgeted<R> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        let left = self.budget.load(Ordering::Relaxed);
        if left == 0 {
            return Err(std::io::Error::other("the file is too large"));
        }
        let cap = usize::try_from(left).unwrap_or(usize::MAX).min(buf.len());
        let n = self.r.read(&mut buf[..cap])?;
        self.budget.fetch_sub(
            u64::try_from(n).unwrap_or(left).min(left),
            Ordering::Relaxed,
        );
        Ok(n)
    }
}

fn header(r: &ureq::http::Response<ureq::Body>, name: &str) -> Option<String> {
    r.headers()
        .get(name)
        .and_then(|v| v.to_str().ok())
        .map(str::to_owned)
}

impl HttpSource {
    /// The bytes from `offset` on. Offset 0 learns the length and whether the server takes
    /// ranges; a later offset needs both.
    ///
    /// # Errors
    /// [`HttpError`]; a status other than 2xx (206 for a range) is [`HttpError::Transport`].
    pub fn open_at(&mut self, offset: u64) -> Result<Box<dyn Read + Send>, HttpError> {
        // Connecting and the response headers; the body then flows at its pace.
        let open = self.config.open_timeout;
        let agent = agent(&self.config, &self.target, |b| {
            b.timeout_connect(Some(open))
                .timeout_recv_response(Some(open))
        })?;
        let mut req = agent.get(self.target.uri.to_string());
        if offset > 0 {
            req = req.header("Range", &format!("bytes={offset}-"));
        }
        let response = req.call().map_err(map_error)?;
        let status = response.status().as_u16();
        let ok = if offset > 0 {
            status == 206
        } else {
            (200..300).contains(&status)
        };
        if !ok {
            return Err(HttpError::Transport(format!("status {status}")));
        }
        if offset == 0 {
            self.len = header(&response, "content-length").and_then(|v| v.parse().ok());
            self.ranges = header(&response, "accept-ranges").is_some_and(|v| v == "bytes");
        }
        let left = self.budget.load(Ordering::Relaxed);
        let reader = response.into_body().into_with_config().limit(left).reader();
        Ok(Box::new(Budgeted {
            r: reader,
            budget: Arc::clone(&self.budget),
        }))
    }

    /// The file's length, once offset 0 was opened (when the server said).
    #[must_use]
    pub const fn size(&self) -> Option<u64> {
        self.len
    }

    /// Whether the server takes byte ranges (known once offset 0 was opened).
    #[must_use]
    pub const fn ranges(&self) -> bool {
        self.ranges
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;

    const TRACK: &[u8] = b"OggS-a-track-of-some-bytes";

    fn local(port: u16) -> Capabilities {
        Capabilities {
            local_network: vec![format!("127.0.0.1:{port}")],
            ..Capabilities::default()
        }
    }

    fn read(mut r: Box<dyn Read + Send>) -> Vec<u8> {
        let mut v = Vec::new();
        r.read_to_end(&mut v).unwrap();
        v
    }

    #[test]
    fn a_slow_media_server_opens_within_a_raised_limit() {
        // The server's first byte comes later than the short limit allows, but well within
        // the raised one; the range re-open gets the same time.
        let (port, server) = super::super::slow::serve(2, Duration::from_millis(600), TRACK);
        let config = HttpConfig {
            open_timeout: Duration::from_secs(5),
            // The fetch ceiling does not apply to media.
            timeout: Duration::from_millis(100),
            ..HttpConfig::default()
        };
        let url = format!("http://127.0.0.1:{port}/track.ogg");
        let mut s = http_source(&config, &local(port), &url, 1 << 20).unwrap();
        assert_eq!(read(s.open_at(0).unwrap()), TRACK);
        assert_eq!((s.size(), s.ranges()), (Some(TRACK.len() as u64), true));
        assert_eq!(read(s.open_at(5).unwrap()), &TRACK[5..]);
        let heads = server.join().unwrap();
        assert!(heads[1].contains("bytes=5-"), "{}", heads[1]);
    }

    #[test]
    fn a_slow_media_server_times_out_past_the_limit() {
        let (port, server) = super::super::slow::serve(1, Duration::from_millis(600), TRACK);
        let config = HttpConfig {
            open_timeout: Duration::from_millis(200),
            ..HttpConfig::default()
        };
        let url = format!("http://127.0.0.1:{port}/track.ogg");
        let mut s = http_source(&config, &local(port), &url, 1 << 20).unwrap();
        assert_eq!(s.open_at(0).err(), Some(HttpError::Timeout));
        server.join().unwrap();
    }
}
