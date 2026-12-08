//! Member, membership and signal events (§9.2, §10.5).

use crate::prelude::*;

use crate::command::signal::PresenceStatus;
use crate::model::MembershipState;

/// `member.roles_updated`: `{member_id, role_ids}`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MemberRolesUpdated {
    /// The member.
    pub member_id: MemberId,
    /// The member's roles now.
    pub role_ids: Vec<RoleId>,
}

/// `member.timed_out`: `{member_id, until}`.
///
/// SPEC: `until` is nullable here because `member.timeout` with `null` clears a timeout and
/// emits the same event.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct MemberTimedOut {
    /// The member.
    pub member_id: MemberId,
    /// End of the timeout, ms; `null` = cleared.
    pub until: Option<u64>,
}

/// `member.banned` and `member.unbanned`: `{member_id, reason?}`, to holders of
/// `BAN_MEMBERS` or `VIEW_AUDIT_LOG` (the envelope's `actor_id` is who banned or unbanned).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MemberBanChanged {
    /// The member.
    pub member_id: MemberId,
    /// The moderator's reason.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

/// `member.left`: `{member_id}`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct MemberLeft {
    /// The member.
    pub member_id: MemberId,
}

/// `member.removed`: `{reason}`, to the subject only; then the session ends.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct MemberRemoved {
    /// Why.
    pub reason: RemovalReason,
}

/// `reason: {t: "kicked" | "banned" | "left" | "rejected" | "expired"}`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(tag = "t", content = "c", rename_all = "snake_case")]
pub enum RemovalReason {
    /// `member.kick`.
    Kicked,
    /// `member.ban`.
    Banned,
    /// `community.leave`.
    Left,
    /// `membership.reject`.
    Rejected,
    /// Pending request expired.
    Expired,
}

/// `membership.updated`: `{member_id, state, until?}`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct MembershipUpdated {
    /// The member.
    pub member_id: MemberId,
    /// The new state.
    pub state: MembershipState,
    /// End of a suspension, ms.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub until: Option<u64>,
}

/// `signal.typing` live event (§10.5): the channel's whole list of others typing, which
/// replaces the one before: `{channel_id, typing_seq, member_ids}` in a `named` channel,
/// `{channel_id, typing_seq, count}` in an `anonymous` one (who is typing is never sent
/// there). An empty list (no `member_ids`, or `count` 0) means nobody. A list whose
/// `typing_seq` is not above the last one applied for the channel is stale.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TypingSignal {
    /// The channel.
    pub channel_id: ChannelId,
    /// Members typing in it (`named` channels); absent in `anonymous` ones.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub member_ids: Vec<MemberId>,
    /// How many others are typing (`anonymous` channels): 1, 2, or 3 meaning "three or
    /// more" ([`TYPING_COUNT_CAP`](crate::limits::TYPING_COUNT_CAP)).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub count: Option<u32>,
    /// Increases with every list the host sends for any channel.
    #[serde(default)]
    pub typing_seq: u64,
}

/// `signal.presence` live event (§10.5): `{presences: [PresenceSignal]}`, the members whose
/// presence as others see it changed since the community's previous one (at most one per
/// 3 s), sorted by member id; the shape of the `presence.list` response.
///
/// SPEC: §9.2 gives one `{member_id, status, activity?}` per event; a list per window keeps
/// a reconnection storm from costing one message per member per recipient.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PresenceSignals {
    /// The changed presences; never empty.
    pub presences: Vec<PresenceSignal>,
}

/// One member's presence as others see it (`presence.list`, `signal.presence`, §10.5). The
/// sender's `viewing` is never forwarded.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PresenceSignal {
    /// The member.
    pub member_id: MemberId,
    /// Presence status.
    pub status: PresenceStatus,
    /// What the member is doing; never with `offline`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub activity: Option<crate::command::object::Activity>,
}
