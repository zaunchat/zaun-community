//! Bot manifests, grants and the public bot card (specification §8.13).

mod check;
pub mod events;
mod source;

pub use check::{config_key_ok, host_pattern_ok, local_address_ok};
pub use source::{BotSource, SourceKind};

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::bits::Permissions;
use crate::ids::{BotId, MemberId, PublisherId};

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

/// A bot's grants: permission bits (its managed role) and capabilities.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Grants {
    /// The managed role's bits.
    pub permissions: Permissions,
    /// Capabilities.
    pub capabilities: Capabilities,
}

impl Grants {
    /// Whether `self` asks for nothing beyond `other`.
    #[must_use]
    pub fn within(&self, other: &Self) -> bool {
        other.permissions.contains(self.permissions)
            && self.capabilities.within(&other.capabilities)
    }

    /// What both allow.
    #[must_use]
    pub fn intersect(&self, other: &Self) -> Self {
        Self {
            permissions: self.permissions & other.permissions,
            capabilities: self.capabilities.intersect(&other.capabilities),
        }
    }
}

/// Resource limits a manifest asks for; the host may lower them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct ManifestLimits {
    /// Memory, bytes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub memory_bytes: Option<u64>,
    /// CPU per call, ms.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cpu_ms: Option<u32>,
}

/// One setting a bot declares in its manifest's `config` table; the owner sets its value.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConfigKey {
    /// What it is, shown to the owner (1-200 scalars).
    pub description: String,
    /// Used while the owner has set nothing (≤ 4 KiB); never for a secret.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default: Option<String>,
    /// Masked wherever it is shown, and never logged.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub secret: bool,
}

/// The manifest inside a bot package (§8.13).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Manifest {
    /// Lowercase reverse-DNS, equal to the signed header.
    pub app_id: String,
    /// Semantic version, equal to the signed header.
    pub version: String,
    /// The bot member's display name, 1–32 scalars.
    pub name: String,
    /// ≤ 400 scalars.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    /// Permission bits it asks for.
    #[serde(default)]
    pub permissions: Permissions,
    /// Capabilities it asks for.
    #[serde(default)]
    pub capabilities: Capabilities,
    /// Event types it wants delivered.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub events: Vec<String>,
    /// Requested limits.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limits: Option<ManifestLimits>,
    /// Where newer packages are published.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub update_url: Option<String>,
    /// Settings the owner sets (`bot.configure`): key (`[a-z][a-z0-9_]{0,63}`, ≤ 32) to
    /// description, default and whether it is secret.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub config: BTreeMap<String, ConfigKey>,
}

impl Manifest {
    /// What the manifest asks for.
    #[must_use]
    pub fn request(&self) -> Grants {
        Grants {
            permissions: self.permissions,
            capabilities: self.capabilities.clone(),
        }
    }
}

/// `state` of an installed bot.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BotState {
    /// Running.
    Enabled,
    /// Stopped by the owner or the operator.
    Disabled,
    /// An update waits for the owner to grant more.
    PendingApproval,
    /// Stopped after repeated crashes.
    Crashed,
}

/// `kind` of a bot.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BotKind {
    /// A WebAssembly component the host runs.
    Hosted,
    /// A member connecting over SimpleX that the owner marked as a bot.
    External,
}

/// The public description of an installed bot, visible to every member (§8.13).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BotCard {
    /// The installation.
    pub bot_id: BotId,
    /// Its member.
    pub member_id: MemberId,
    /// From the package; for an external bot, its `name`.
    pub app_id: String,
    /// Display name.
    pub name: String,
    /// ≤ 400 scalars.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    /// Package version; `""` for an external bot.
    pub version: String,
    /// The package signer; none for an external bot.
    pub publisher: Option<PublisherId>,
    /// False for an unsigned development package.
    pub signed: bool,
    /// Hosted or external.
    pub kind: BotKind,
    /// Running state.
    pub state: BotState,
    /// The managed role's bits.
    pub permissions: Permissions,
    /// Effective capabilities.
    pub capabilities: Capabilities,
    /// While `pending_approval`: what the waiting update asks for.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub requested: Option<Grants>,
    /// Event types delivered to it.
    #[serde(default)]
    pub events: Vec<String>,
    /// The settings it declares (never their values): a member can see that it is configured
    /// with, say, an API key.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub config: BTreeMap<String, ConfigKey>,
    /// Install time, ms.
    pub installed_at: u64,
    /// The owner who installed it; none when the operator did.
    pub installed_by: Option<MemberId>,
    /// Last package change, ms.
    pub updated_at: u64,
    /// Last grant change, ms.
    pub granted_at: u64,
    /// The registry the running package was verified through. Absent from hosts that do not
    /// record it, and for bots installed before they did: a client then shows no mark, as for
    /// `direct`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<BotSource>,
}
