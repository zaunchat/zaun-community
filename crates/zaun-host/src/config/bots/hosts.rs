//! The host names and proxies `[bots]` accepts.

/// A DNS name in lower case, optionally with one leading `*.` label: `api.example.org`,
/// `*.example.org`.
#[must_use]
pub fn valid_host(host: &str) -> bool {
    let name = host.strip_prefix("*.").unwrap_or(host);
    let label = |l: &str| {
        (1..=63).contains(&l.len())
            && l.bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
            && !l.starts_with('-')
            && !l.ends_with('-')
    };
    name.len() <= 253 && name.contains('.') && name.split('.').all(label)
}

pub(super) fn valid_proxy(url: &str) -> bool {
    let Some(rest) = ["socks5h://", "http://"]
        .iter()
        .find_map(|s| url.strip_prefix(s))
    else {
        return false;
    };
    let authority = rest.strip_suffix('/').unwrap_or(rest);
    !authority.is_empty()
        && !authority.contains(['@', '/', '?', '#'])
        && authority.bytes().all(|b| b.is_ascii_graphic())
}
