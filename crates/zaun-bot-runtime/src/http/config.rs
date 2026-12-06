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
