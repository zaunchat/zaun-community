//! The channel object, overrides and retention (specification §8.2, permissions §2.2).

use crate::prelude::*;

use serde_json::{Map, Value};

use crate::model::{ChannelKind, DistributionMode, HistoryAccess, TypingMode};

/// A channel or category as members see it (§8.2).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Channel {
    /// Host-assigned id.
    pub channel_id: ChannelId,
    /// The kind.
    pub kind: ChannelKind,
    /// 1–100 scalars.
    pub name: String,
    /// ≤ 1 024 scalars.
    pub topic: Option<String>,
    /// The parent category; categories have none.
    pub parent_id: Option<ChannelId>,
    /// Position among siblings.
    pub position: u32,
    /// 0–21 600 s (§8.7).
    pub slowmode_s: u32,
    /// The `locked` flag (permissions §3.3, step 7d).
    pub locked: bool,
    /// Who sees typing in the channel (§10.5); absent means `named`, and `named` is written
    /// absent.
    #[serde(default, skip_serializing_if = "TypingMode::is_named")]
    pub typing: TypingMode,
    /// Retention settings.
    pub retention: Retention,
    /// Whether the effective overrides are the parent's (permissions §2.4).
    pub sync_with_parent: bool,
    /// History access policy (ADR-0014).
    pub history: HistoryAccess,
    /// Incremented on each `history` change.
    pub history_rev: u64,
    /// Host-chosen distribution mode; clients never send it.
    pub distribution: DistributionMode,
    /// The channel's own overrides.
    pub overrides: Vec<Override>,
    /// SPEC: shown only as `{}` in §8.2 and never defined; kept as an opaque object.
    #[serde(default)]
    pub config: Map<String, Value>,
    /// `sync.snapshot` only: the latest `channel_seq` (§10.1).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub head_seq: Option<u64>,
    /// Voice channels: the most participants, when limited (§8.12).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub user_limit: Option<u32>,
    /// Voice channels: the Opus bitrate every participant encodes its audio at, bits per
    /// second (§8.12), the default when none was set; absent for other kinds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bitrate: Option<u32>,
    /// `sync.snapshot` of a voice channel: who is in it now, without key packages (§8.12).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub voice_participants: Option<Vec<super::VoiceParticipant>>,
    /// A `dm` channel's two members, sorted by id bytes (§8.15); absent otherwise.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub participants: Vec<MemberId>,
    /// End-to-end encrypted (ADR-0023): messages are sealed to the members who may view the
    /// channel, and the host stores ciphertext only. Fixed at creation; absent means `false`.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub encrypted: bool,
}

/// Message retention of a channel (§8.2).
///
/// SPEC: the spec gives no bounds or semantics; this crate requires each set value ≥ 1 and
/// below 2^53, and lets `null` mean "no limit".
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Retention {
    /// Maximum message age in seconds.
    pub max_age_s: Option<u64>,
    /// Maximum number of messages kept.
    pub max_count: Option<u64>,
}

impl Retention {
    pub(crate) fn check(&self, field: &str) -> Result<(), BodyError> {
        for value in [self.max_age_s, self.max_count].into_iter().flatten() {
            check::range(field, value, 1, check::JSON_SAFE_MAX)?;
        }
        Ok(())
    }
}

/// A permission override on a channel or category (permissions §2.2).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Override {
    /// Whom it applies to.
    pub target: OverrideTarget,
    /// Bits allowed.
    pub allow: Permissions,
    /// Bits denied.
    pub deny: Permissions,
}

impl Override {
    /// `allow & deny == 0` and no known bit outside `CHANNEL_SCOPED` (permissions §2.2).
    /// Unknown bits pass here: only the host knows which are already stored, and it rejects
    /// the newly set ones (`validate_override`, permissions §1.2).
    pub(crate) fn check(&self, field: &str) -> Result<(), BodyError> {
        if self.allow.intersects(self.deny) {
            return Err(BodyError::bad(field, "allow and deny overlap"));
        }
        // Known bits only: bitflags' `!` would truncate, so intersect with `KNOWN` first.
        if (self.allow.union(self.deny) & Permissions::KNOWN)
            .intersects(Permissions::COMMUNITY_SCOPED)
        {
            return Err(BodyError::bad(
                field,
                "only channel-scoped bits may be overridden",
            ));
        }
        Ok(())
    }
}

/// The subject of an override: `{"t":"role","c":RoleId}` or `{"t":"member","c":MemberId}`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(tag = "t", content = "c", rename_all = "snake_case")]
pub enum OverrideTarget {
    /// A role (including `@everyone`).
    Role(RoleId),
    /// A single member.
    Member(MemberId),
}

/// One entry of `channel.reorder` and `channel.reordered` (§8.2, §9.2).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChannelPosition {
    /// The channel moved.
    pub channel_id: ChannelId,
    /// Its new position.
    pub position: u32,
    /// Its new parent. Required, `null` = top level.
    #[serde(deserialize_with = "check::nullable::deserialize")]
    pub parent_id: Option<ChannelId>,
}
