//! [`HttpConfig`]: the operator's settings for bot HTTPS.

use std::time::Duration;

/// Operator settings for bot requests.
#[derive(Debug, Clone)]
pub struct HttpConfig {
    /// Route requests to `network` hosts through this proxy (`socks5h://…`, `http://…`).
    /// The proxy resolves the name: nothing is looked up locally (a lookup would leak every
    /// name past a `socks5h` proxy, and its answer would not be the address the proxy
    /// connects to), so what the proxy may reach is the operator's to restrict.
    pub proxy: Option<String>,
    /// Longest a bot's [`fetch`](super::fetch) may take, start to end (`[bots]
    /// http_timeout_secs`). A bot may ask for less, never more.
    pub timeout: Duration,
    /// How long a media URL (voice playback, [`open_stream`](super::open_stream)) may take to
    /// connect and send its response headers, for the first request and every range re-open
    /// (`[bots] media_open_timeout_secs`). The body then flows at its own pace.
    pub open_timeout: Duration,
    /// Largest response body, bytes.
    pub body_max: u64,
}

impl Default for HttpConfig {
    fn default() -> Self {
        Self {
            proxy: None,
            timeout: Duration::from_secs(10),
            open_timeout: Duration::from_secs(10),
            body_max: 4 << 20,
        }
    }
}
