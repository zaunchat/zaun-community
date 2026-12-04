//! Where an installed bot came from: the badge source on the bot card (§8.13).

use serde::{Deserialize, Serialize};

use crate::ids::PublisherId;

/// Which registry, if any, vouched for a bot's running package.
///
/// Only the host decides it, and only from the key that verified a registry catalog: `official`
/// and `community` mean the host's own built-in pinned key for that registry, never a name or a
/// field of the catalog. A value this crate does not know reads as [`SourceKind::Direct`], so a
/// newer host never breaks an older client and never earns a mark it cannot check.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SourceKind {
    /// A catalog signed by the official registry key built into the host.
    Official,
    /// A catalog signed by the community registry key built into the host.
    Community,
    /// A catalog signed by another registry key the operator configured.
    ThirdParty,
    /// No verified catalog: a file, a bare URL, or a source that did not verify.
    #[serde(other)]
    Direct,
}

/// `BotCard.source`: the registry the running package was verified through.
///
/// `registry_id` and `registry_name` are present for every kind except `direct`. A client shows
/// the Official or Community mark only when `registry_id` also equals the key id the client
/// itself pins for that registry; otherwise it shows the third-party label.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BotSource {
    /// Official, community, third party or direct.
    pub kind: SourceKind,
    /// The registry key's id (`SHA3-256("zaun/publisher-id/v1" ‖ 0x00 ‖ key)`, the same
    /// derivation as a publisher id): the catalog's `registry.id`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub registry_id: Option<PublisherId>,
    /// The operator's name for the registry in the host's configuration (1–64 scalars), such
    /// as `official`, `community` or `acme`. A label, never a source of trust.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub registry_name: Option<String>,
}

impl BotSource {
    /// A bot with no verified registry source.
    #[must_use]
    pub const fn direct() -> Self {
        Self {
            kind: SourceKind::Direct,
            registry_id: None,
            registry_name: None,
        }
    }

    /// Whether this source names a registry: any kind but `direct`, with its id.
    #[must_use]
    pub const fn from_registry(&self) -> bool {
        !matches!(self.kind, SourceKind::Direct) && self.registry_id.is_some()
    }
}
