//! Direct messages between a bot and a member (specification §8.15), and the member's own
//! setting for them.

use crate::prelude::*;

use super::object::Channel;
use super::{BodyError, Validate};

/// `dm.open`: the DM with `member_id`, created when there is none (idempotent per pair).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Open {
    /// The other participant: a member when a bot opens it, a bot when a member does.
    pub member_id: MemberId,
}

/// `dm.close`: hides the DM for the actor.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Close {
    /// The DM.
    pub channel_id: ChannelId,
}

/// `dm.list`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct List {}

/// `dm.list` response: the actor's open DMs.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Channels {
    /// Channel objects of kind `dm`.
    pub channels: Vec<Channel>,
}

/// `member.settings.get`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct SettingsGet {}

/// Who may send this member direct-message requests in the community (ADR-0025).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DmRequestsFrom {
    /// Any member who is not blocked (the default).
    #[default]
    Everyone,
    /// No one.
    Nobody,
}

/// `member.settings.update`: absent fields stay.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct SettingsUpdate {
    /// Whether bots may open DMs with this member.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dms_from_bots: Option<bool>,
    /// Who may send this member direct-message requests (capability `dms.members`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dm_requests: Option<DmRequestsFrom>,
}

/// The member's settings (`member.settings.get` / `.update` response).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Settings {
    /// Whether bots may open DMs with this member (default true).
    pub dms_from_bots: bool,
    /// Who may send this member direct-message requests (default everyone).
    #[serde(default)]
    pub dm_requests: DmRequestsFrom,
}

macro_rules! no_checks {
    ($($t:ty),*) => {
        $(impl Validate for $t {
            fn validate(&self) -> Result<(), BodyError> {
                Ok(())
            }
        })*
    };
}
no_checks!(Open, Close, List, SettingsGet, SettingsUpdate);
