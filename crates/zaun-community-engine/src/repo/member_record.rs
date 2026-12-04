//! The `members` row type (`schema.md`; specification §6.4).

use zaun_community_protocol::ids::{BotId, InviteId, MemberId};
use zaun_community_protocol::model::MembershipState;

/// `members.exit_reason`: why a member is in state `left`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ExitReason {
    /// `community.leave`.
    Left,
    /// `member.kick`.
    Kicked,
    /// `membership.reject`.
    Rejected,
    /// The pending request expired.
    Expired,
}

impl ExitReason {
    /// The stored text.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Left => "left",
            Self::Kicked => "kicked",
            Self::Rejected => "rejected",
            Self::Expired => "expired",
        }
    }

    /// Parses the stored text.
    #[must_use]
    pub fn parse(text: &str) -> Option<Self> {
        [Self::Left, Self::Kicked, Self::Rejected, Self::Expired]
            .into_iter()
            .find(|r| r.as_str() == text)
    }
}

/// A `members` row, without its community (passed separately; see [`crate::repo`]).
///
/// The schema's `CHECK`s apply: `suspended` ⇔ `state_before_suspension`, `left` ⇔
/// `exit_reason`, `probation` needs `probation_until`, and every state but `pending`, `left`
/// and `banned` needs `joined_at`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MemberRecord {
    /// Host-assigned, community-scoped id.
    pub member_id: MemberId,
    /// Canonical composite public key (ADR-0011).
    pub member_key: Vec<u8>,
    /// Hash of the member key; unique per community, the key of bans.
    pub member_key_hash: [u8; 32],
    /// Display name.
    pub nickname: Option<String>,
    /// Lifecycle state.
    pub state: MembershipState,
    /// `probation` or `active`, while `suspended`.
    pub state_before_suspension: Option<MembershipState>,
    /// Set exactly while `left`.
    pub exit_reason: Option<ExitReason>,
    /// First admission step for this key.
    pub requested_at: u64,
    /// When the member first left `pending`.
    pub joined_at: Option<u64>,
    /// When a moderator approved it.
    pub approved_at: Option<u64>,
    /// The approving moderator.
    pub approved_by: Option<MemberId>,
    /// End of probation; `None` once active.
    pub probation_until: Option<u64>,
    /// End of suspension; `None` = until restored.
    pub suspended_until: Option<u64>,
    /// When it left.
    pub left_at: Option<u64>,
    /// Timeout end; `None` or past = not timed out.
    pub timeout_until: Option<u64>,
    /// The invitation it redeemed (moderators only).
    pub invited_by_invite: Option<InviteId>,
    /// Its sponsor (moderators only).
    pub sponsor_member_id: Option<MemberId>,
    /// Set for a bot member (specification §8.13).
    pub bot_id: Option<BotId>,
}

impl MemberRecord {
    /// A `pending` member with every optional field empty.
    #[must_use]
    pub const fn pending(
        member_id: MemberId,
        member_key: Vec<u8>,
        member_key_hash: [u8; 32],
        requested_at: u64,
    ) -> Self {
        Self {
            member_id,
            member_key,
            member_key_hash,
            nickname: None,
            state: MembershipState::Pending,
            state_before_suspension: None,
            exit_reason: None,
            requested_at,
            joined_at: None,
            approved_at: None,
            approved_by: None,
            probation_until: None,
            suspended_until: None,
            left_at: None,
            timeout_until: None,
            invited_by_invite: None,
            sponsor_member_id: None,
            bot_id: None,
        }
    }
}
