//! Fetching through `[bots] http_proxy`. The proxy resolves host names itself (`socks5h://`
//! and `http://` CONNECT both send the name), so a local lookup would only leak the
//! registry's name to the local resolver, or fail on a host with no local DNS. [`Proxied`]
//! never looks a name up: it hands the library a placeholder address, which the library's
//! `HttpFetch` ignores when a proxy is set. The private-address check needs a direct
//! connection, so through a proxy the host and redirect lists are what limit a fetch.

use std::net::{IpAddr, Ipv4Addr};

use url::Url;
use zaun_registry::Diagnostic;
use zaun_registry::fetch::{Fetch, FetchPolicy, HttpFetch, Reply};

/// [`HttpFetch`] through a proxy, without local name lookups.
#[derive(Debug)]
pub struct Proxied(pub HttpFetch);

impl Fetch for Proxied {
    fn resolve(&self, _host: &str) -> Result<Vec<IpAddr>, Diagnostic> {
        Ok(vec![IpAddr::V4(Ipv4Addr::UNSPECIFIED)])
    }

    fn exchange(
        &self,
        url: &Url,
        addrs: &[IpAddr],
        policy: &FetchPolicy,
    ) -> Result<Reply, Diagnostic> {
        self.0.exchange(url, addrs, policy)
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used)]

    use super::*;

    #[test]
    fn no_local_lookup_through_a_proxy() {
        // A name that cannot resolve anywhere: a local lookup would fail.
        let p = Proxied(HttpFetch::with_proxy("socks5h://127.0.0.1:9"));
        assert_eq!(
            p.resolve("registry.invalid").unwrap(),
            [IpAddr::V4(Ipv4Addr::UNSPECIFIED)]
        );
    }
}
