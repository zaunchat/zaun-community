//! What a bot may do (specification §8.13): permission bits and capabilities. The effective
//! grants are the manifest's request ∩ the installer's choice ∩ the operator's ceiling.

/// Capabilities beyond permission bits.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Capabilities {
    /// Read the content of messages that do not mention the bot.
    pub message_content: bool,
    /// `member.list` / `member.get`.
    pub members: bool,
    /// Receive presence.
    pub presence: bool,
    /// Schedule timers.
    pub timers: bool,
    /// Upload files for messages.
    pub attachments: bool,
    /// Join voice channels and play audio (ADR-0020).
    pub voice: bool,
    /// Direct messages with members (§8.15).
    pub dms: bool,
    /// Key-value storage quota, bytes.
    pub storage_bytes: u64,
    /// Host patterns for outbound HTTPS: an exact DNS name, `*.example.org` (subdomains
    /// only), or `*` (any host; only meaningful in an operator ceiling).
    pub network: Vec<String>,
    /// Exact `host:port` addresses next to the host, reached over http or https even at
    /// private addresses (`local_network`; never through the operator's proxy).
    pub local_network: Vec<String>,
}

/// A bot's effective grants.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Grants {
    /// Permission bits of the managed role (`permissions.md` §1).
    pub permissions: u64,
    /// Capabilities.
    pub capabilities: Capabilities,
}

impl Capabilities {
    /// What both allow. A network pattern survives when `other` covers it.
    #[must_use]
    pub fn intersect(&self, other: &Self) -> Self {
        let network = self
            .network
            .iter()
            .filter(|p| other.network.iter().any(|o| covers(o, p)))
            .cloned()
            .collect();
        Self {
            message_content: self.message_content && other.message_content,
            members: self.members && other.members,
            presence: self.presence && other.presence,
            timers: self.timers && other.timers,
            attachments: self.attachments && other.attachments,
            voice: self.voice && other.voice,
            dms: self.dms && other.dms,
            storage_bytes: self.storage_bytes.min(other.storage_bytes),
            network,
            local_network: self
                .local_network
                .iter()
                .filter(|a| other.local_network.contains(a))
                .cloned()
                .collect(),
        }
    }

    /// Whether everything `self` allows, `other` allows too.
    #[must_use]
    pub fn within(&self, other: &Self) -> bool {
        self.intersect(other) == *self
    }

    /// Whether `addr` (`host:port`, host lowercase, IPv6 in brackets) is a `local_network`
    /// grant.
    #[must_use]
    pub fn allows_local(&self, addr: &str) -> bool {
        self.local_network.iter().any(|a| a == addr)
    }

    /// Whether a request to `host` is allowed.
    #[must_use]
    pub fn allows_host(&self, host: &str) -> bool {
        self.network.iter().any(|p| host_matches(p, host))
    }
}

impl Grants {
    /// `manifest ∩ installer ∩ ceiling`.
    #[must_use]
    pub fn effective(manifest: &Self, installer: &Self, ceiling: &Self) -> Self {
        Self {
            permissions: manifest.permissions & installer.permissions & ceiling.permissions,
            capabilities: manifest
                .capabilities
                .intersect(&installer.capabilities)
                .intersect(&ceiling.capabilities),
        }
    }

    /// Whether `self` asks for nothing beyond `other` (an update that applies without
    /// review, ADR-0019 §4).
    #[must_use]
    pub fn within(&self, other: &Self) -> bool {
        self.permissions & !other.permissions == 0 && self.capabilities.within(&other.capabilities)
    }
}

/// Whether `pattern` matches the DNS name `host` (ASCII case-insensitive; a trailing dot is
/// ignored). `*.d` matches subdomains of `d` but not `d` itself; `*` matches everything.
#[must_use]
pub fn host_matches(pattern: &str, host: &str) -> bool {
    let host = host.trim_end_matches('.').to_ascii_lowercase();
    let pattern = pattern.trim_end_matches('.').to_ascii_lowercase();
    if host.is_empty() {
        return false;
    }
    match pattern.strip_prefix("*.") {
        _ if pattern == "*" => true,
        Some(domain) => host.len() > domain.len() + 1 && host.ends_with(&format!(".{domain}")),
        None => host == pattern,
    }
}

/// Whether every host `inner` matches, `outer` matches too.
fn covers(outer: &str, inner: &str) -> bool {
    if outer == "*" {
        return true;
    }
    match inner.strip_prefix("*.") {
        // `*.a.b` is covered by `*.b` or `*.a.b`, never by an exact name.
        Some(domain) => {
            outer.starts_with("*.")
                && (outer[2..].eq_ignore_ascii_case(domain) || host_matches(outer, domain))
        }
        None => inner != "*" && host_matches(outer, inner),
    }
}

#[cfg(test)]
mod tests;
