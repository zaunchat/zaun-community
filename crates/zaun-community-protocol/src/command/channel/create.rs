//! `channel.create` (§8.2).

use crate::prelude::*;

use super::rules::{check_bitrate, check_kind, check_overrides, check_user_limit};
use crate::command::object::{Override, Retention};
use crate::limits::{CHANNEL_NAME, CHANNEL_TOPIC_MAX, SLOWMODE_MAX_S};
use crate::model::{ChannelKind, TypingMode};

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
    /// `text` and `announcement` only: end-to-end encrypted (ADR-0023). Fixed for the
    /// channel's life; its history access is `since_joined`.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub encrypted: bool,
    /// Voice channels only: the Opus bitrate every participant encodes its audio at, bits
    /// per second, 8 000–128 000; absent = [`VOICE_BITRATE_DEFAULT`].
    ///
    /// [`VOICE_BITRATE_DEFAULT`]: crate::limits::VOICE_BITRATE_DEFAULT
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bitrate: Option<u32>,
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
        if self.encrypted && !matches!(self.kind, ChannelKind::Text | ChannelKind::Announcement) {
            return Err(BodyError::bad(
                "encrypted",
                "text and announcement channels only",
            ));
        }
        if let Some(bps) = self.bitrate {
            if self.kind != ChannelKind::Voice {
                return Err(BodyError::bad("bitrate", "voice channels only"));
            }
            check_bitrate(bps)?;
        }
        check_overrides("overrides", self.overrides.as_deref().unwrap_or_default())?;
        self.retention.map_or(Ok(()), |r| r.check("retention"))
    }
}
