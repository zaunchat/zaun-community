//! Channel commands (specification §8.2, permissions §2, §4.4). Responses are
//! [`Channel`](super::object::Channel) or `{}`.
//!
//! SPEC: §8.2 lists `channel_id` in the bodies of `channel.update`, `channel.delete` and
//! `channel.permissions.update`, while §7.1 puts it on the envelope for channel-scoped
//! commands. It is optional here; [`Command::channel_id`](super::Command::channel_id) gives
//! the body's value and the envelope layer requires one of the two (and equality if both).

use serde::{Deserialize, Serialize};

mod validate;

use super::object::{ChannelPosition, Override, OverrideTarget, Retention};
use super::{BodyError, Validate, check};
use crate::ids::ChannelId;
use crate::json::Patch;
use crate::limits::{
    CHANNEL_NAME, CHANNEL_TOPIC_MAX, OVERRIDES_PER_CHANNEL, SLOWMODE_MAX_S, VOICE_USER_LIMIT,
};
use crate::model::{ChannelKind, HistoryAccess, TypingMode};

/// `channel.create` (§8.2).
///
/// SPEC: `history` and `sync_with_parent` are not create fields; they take their defaults
/// and change through `channel.update`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Create {
    /// v1: `category`, `text`, `announcement`, `voice`; others are `UNSUPPORTED_FEATURE`.
    pub kind: ChannelKind,
    /// 1–100 scalars.
    pub name: String,
    /// ≤ 1 024 scalars.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub topic: Option<String>,
    /// A category; categories have none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent_id: Option<ChannelId>,
    /// Position among siblings.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub position: Option<u32>,
    /// 0–21 600 s.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub slowmode_s: Option<u32>,
    /// Initial overrides, checked like `channel.permissions.update`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub overrides: Option<Vec<Override>>,
    /// Retention.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub retention: Option<Retention>,
    /// Who sees typing (§10.5); absent: `named`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub typing: Option<TypingMode>,
    /// Voice channels only: the most participants, 1–99 (also capped by the host's
    /// `mesh_max`); absent = the host's cap.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub user_limit: Option<u32>,
}

/// `channel.update` (§8.2): any of the fields; `null` clears only `topic` and `parent_id`.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Update {
    /// The channel (or on the envelope).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub channel_id: Option<ChannelId>,
    /// New name.
    #[serde(default, skip_serializing_if = "Patch::is_keep")]
    pub name: Patch<String>,
    /// New topic; `null` clears.
    #[serde(default, skip_serializing_if = "Patch::is_keep")]
    pub topic: Patch<String>,
    /// New parent; `null` moves to the top level.
    #[serde(default, skip_serializing_if = "Patch::is_keep")]
    pub parent_id: Patch<ChannelId>,
    /// New slowmode.
    #[serde(default, skip_serializing_if = "Patch::is_keep")]
    pub slowmode_s: Patch<u32>,
    /// Lock or unlock.
    #[serde(default, skip_serializing_if = "Patch::is_keep")]
    pub locked: Patch<bool>,
    /// Who sees typing (§10.5): `named`, `anonymous` or `off`.
    #[serde(default, skip_serializing_if = "Patch::is_keep")]
    pub typing: Patch<TypingMode>,
    /// New retention.
    #[serde(default, skip_serializing_if = "Patch::is_keep")]
    pub retention: Patch<Retention>,
    /// Re-link to or detach from the parent's overrides.
    #[serde(default, skip_serializing_if = "Patch::is_keep")]
    pub sync_with_parent: Patch<bool>,
    /// New history policy (increments `history_rev`).
    #[serde(default, skip_serializing_if = "Patch::is_keep")]
    pub history: Patch<HistoryAccess>,
    /// Experimental (Appendix A); owner only.
    #[serde(default, skip_serializing_if = "Patch::is_keep")]
    pub public_distribution: Patch<bool>,
    /// Voice channels only: new `user_limit` (1–99); `null` removes it.
    #[serde(default, skip_serializing_if = "Patch::is_keep")]
    pub user_limit: Patch<u32>,
}

/// `channel.delete` (§8.2).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Delete {
    /// The channel (or on the envelope).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub channel_id: Option<ChannelId>,
}

/// `channel.reorder` (§8.2).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Reorder {
    /// 1–500 entries, each channel at most once.
    pub positions: Vec<ChannelPosition>,
}

/// `channel.permissions.update` (§8.2).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PermissionsUpdate {
    /// The channel (or on the envelope).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub channel_id: Option<ChannelId>,
    /// Overrides to create or replace.
    pub set: Vec<Override>,
    /// Override targets to delete.
    pub remove: Vec<OverrideTarget>,
}

pub(crate) fn check_kind(kind: ChannelKind) -> Result<(), BodyError> {
    match kind {
        ChannelKind::Category
        | ChannelKind::Text
        | ChannelKind::Announcement
        | ChannelKind::Voice => Ok(()),
        ChannelKind::Forum => Err(BodyError::unsupported("kind.forum")),
        ChannelKind::Stage => Err(BodyError::unsupported("kind.stage")),
        // DMs are opened with `dm.open` (§8.15), never created as channels.
        ChannelKind::Dm => Err(BodyError::bad("kind", "a dm is opened with dm.open")),
    }
}

pub(crate) fn check_user_limit(n: u32) -> Result<(), BodyError> {
    check::range("user_limit", n, VOICE_USER_LIMIT.0, VOICE_USER_LIMIT.1)
}

fn check_overrides(field: &str, overrides: &[Override]) -> Result<(), BodyError> {
    check::count(field, overrides.len(), OVERRIDES_PER_CHANNEL)?;
    check::unique(field, overrides.iter().map(|o| &o.target))?;
    overrides.iter().try_for_each(|o| o.check(field))
}

fn check_history(history: &HistoryAccess) -> Result<(), BodyError> {
    let (lo, hi) = crate::limits::LAST_N;
    match *history {
        HistoryAccess::LastN(n) => check::range("history", n, lo, hi),
        HistoryAccess::None | HistoryAccess::SinceJoined | HistoryAccess::Full => Ok(()),
    }
}

impl Validate for Create {
    fn validate(&self) -> Result<(), BodyError> {
        check_kind(self.kind)?;
        check::text("name", &self.name, CHANNEL_NAME)?;
        check::opt_text("topic", self.topic.as_deref(), (0, CHANNEL_TOPIC_MAX))?;
        if self.kind == ChannelKind::Category && self.parent_id.is_some() {
            return Err(BodyError::bad("parent_id", "a category has no parent"));
        }
        if let Some(s) = self.slowmode_s {
            check::range("slowmode_s", s, 0, SLOWMODE_MAX_S)?;
        }
        if let Some(n) = self.user_limit {
            if self.kind != ChannelKind::Voice {
                return Err(BodyError::bad("user_limit", "voice channels only"));
            }
            check_user_limit(n)?;
        }
        check_overrides("overrides", self.overrides.as_deref().unwrap_or_default())?;
        self.retention.map_or(Ok(()), |r| r.check("retention"))
    }
}
