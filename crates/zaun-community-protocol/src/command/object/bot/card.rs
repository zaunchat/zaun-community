//! The public bot card (§8.13).

use crate::prelude::*;

use std::collections::BTreeMap;

use super::capabilities::Capabilities;
use super::grants::Grants;
use super::manifest::ConfigKey;
use super::source::BotSource;
use crate::ids::PublisherId;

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
