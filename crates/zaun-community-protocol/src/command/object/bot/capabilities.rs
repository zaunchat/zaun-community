//! What a bot's manifest asks for, and host pattern matching (§8.13).

use serde::{Deserialize, Serialize};

/// What a bot may do beyond its permission bits. Every field defaults to "no".
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Capabilities {
    /// Read the content of messages that do not mention it.
    #[serde(default)]
    pub message_content: bool,
    /// List and read members beyond the authors it sees.
    #[serde(default)]
    pub members: bool,
    /// Receive presence signals.
    #[serde(default)]
    pub presence: bool,
    /// Schedule timers.
    #[serde(default)]
    pub timers: bool,
    /// Upload files for its messages.
    #[serde(default)]
    pub attachments: bool,
    /// Join voice channels and play audio (ADR-0020); `CONNECT` and `SPEAK` still apply.
    #[serde(default)]
    pub voice: bool,
    /// Open direct messages with members and take theirs (§8.15).
    #[serde(default)]
    pub dms: bool,
    /// Read members' posts and edits before anyone receives them, and allow, block or flag
    /// each (§8.13 "Review"). Hosted bots built for `zaun:bot@0.4.0` or later only.
    #[serde(default)]
    pub review: bool,
    /// Key-value storage quota, bytes (≤ 1 GiB).
    #[serde(default)]
    pub storage_bytes: u64,
    /// DNS names it may request over https (≤ 32; a leading `*.` matches subdomains).
    #[serde(default)]
    pub network: Vec<String>,
    /// Exact `host:port` addresses next to the host it may reach over http or https, private
    /// addresses included (≤ 8): a media server on the same machine, say. Only the operator's
    /// ceiling (`[bots] local_network_allow_list`) lets any be granted.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub local_network: Vec<String>,
}

impl Capabilities {
    /// Whether every capability of `self` is also in `other`.
    #[must_use]
    pub fn within(&self, other: &Self) -> bool {
        let flag = |a: bool, b: bool| !a || b;
        flag(self.message_content, other.message_content)
            && flag(self.members, other.members)
            && flag(self.presence, other.presence)
            && flag(self.timers, other.timers)
            && flag(self.attachments, other.attachments)
            && flag(self.voice, other.voice)
            && flag(self.dms, other.dms)
            && flag(self.review, other.review)
            && self.storage_bytes <= other.storage_bytes
            && self
                .network
                .iter()
                .all(|h| other.network.iter().any(|o| host_covers(o, h)))
            && self
                .local_network
                .iter()
                .all(|a| other.local_network.contains(a))
    }

    /// The capabilities only the owner grants, even to a `MANAGE_BOTS` holder (specification
    /// §8.13 "Who manages bots"): those that read every message (`message_content`, `review`),
    /// reach members privately (`dms`), hear voice (`voice`), or send data off the host
    /// (`network`, `local_network`). Everything else is cleared.
    #[must_use]
    pub fn owner_granted(&self) -> Self {
        Self {
            message_content: self.message_content,
            voice: self.voice,
            dms: self.dms,
            review: self.review,
            network: self.network.clone(),
            local_network: self.local_network.clone(),
            ..Self::default()
        }
    }

    /// These capabilities without the owner-granted ones ([`Self::owner_granted`]).
    #[must_use]
    pub fn without_owner_granted(&self) -> Self {
        Self {
            message_content: false,
            voice: false,
            dms: false,
            review: false,
            network: Vec::new(),
            local_network: Vec::new(),
            ..self.clone()
        }
    }

    /// What both allow.
    #[must_use]
    pub fn intersect(&self, other: &Self) -> Self {
        Self {
            message_content: self.message_content && other.message_content,
            members: self.members && other.members,
            presence: self.presence && other.presence,
            timers: self.timers && other.timers,
            attachments: self.attachments && other.attachments,
            voice: self.voice && other.voice,
            dms: self.dms && other.dms,
            review: self.review && other.review,
            storage_bytes: self.storage_bytes.min(other.storage_bytes),
            network: network_intersect(&self.network, &other.network),
            local_network: self
                .local_network
                .iter()
                .filter(|a| other.local_network.contains(a))
                .cloned()
                .collect(),
        }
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

/// Whether every host `inner` (a name or a pattern) matches, `outer` matches too: an
/// operator's `*.example.org` covers `api.example.org` and `*.api.example.org`.
#[must_use]
pub fn host_covers(outer: &str, inner: &str) -> bool {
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

/// The hosts both lists allow: each entry of one that the other covers (`api.example.org`
/// from a request within a ceiling's `*.example.org`), in order, without repeats.
fn network_intersect(a: &[String], b: &[String]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let kept = a
        .iter()
        .filter(|h| b.iter().any(|o| host_covers(o, h)))
        .chain(b.iter().filter(|h| a.iter().any(|o| host_covers(o, h))));
    for h in kept {
        if !out.contains(h) {
            out.push(h.clone());
        }
    }
    out
}
