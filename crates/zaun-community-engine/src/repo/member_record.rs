//! The `members` row type (`schema.md`; specification §6.4).

use zaun_community_protocol::bits::Permissions;
use zaun_community_protocol::ids::{BotId, InviteId, MemberId};
use zaun_community_protocol::model::MembershipState;

/// The stricter admission settings the invitation a member redeemed set (specification §8.6),
/// kept with the member; `None` = the community policy's. The effective value is always the
/// stricter of this and the current policy.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct AdmissionOverride {
    /// Waiting period, s.
    pub waiting_s: Option<u64>,
    /// Probation period, s.
    pub probation_s: Option<u64>,
    /// Messages or reactions needed to end probation.
    pub activity_min: Option<u32>,
    /// Newcomer restrictions, added to the policy's.
    pub newcomer: Option<Permissions>,
}

impl AdmissionOverride {
    /// No override: the policy's values.
    pub const NONE: Self = Self {
        waiting_s: None,
        probation_s: None,
        activity_min: None,
        newcomer: None,
    };

    /// The waiting period in force with policy value `policy_ms`, ms.
    #[must_use]
    pub fn waiting_ms(&self, policy_ms: u64) -> u64 {
        policy_ms.max(self.waiting_s.unwrap_or(0).saturating_mul(1000))
    }

    /// The probation period in force with policy value `policy_s`, s.
    #[must_use]
    pub fn probation_s(&self, policy_s: u64) -> u64 {
        policy_s.max(self.probation_s.unwrap_or(0))
    }

    /// The activity minimum in force with policy value `policy`.
    #[must_use]
    pub fn activity_min(&self, policy: u32) -> u32 {
        policy.max(self.activity_min.unwrap_or(0))
    }

    /// The newcomer restrictions in force with policy mask `policy`.
    #[must_use]
    pub fn newcomer(&self, policy: Permissions) -> Permissions {
        policy | self.newcomer.unwrap_or_else(Permissions::empty)
    }
}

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

/// A `members` row, without its community (passed separately; see [`crate::repo`]) and
/// without its member key.
///
/// The schema's `CHECK`s apply: `suspended` ⇔ `state_before_suspension`, `left` ⇔
/// `exit_reason`, `probation` needs `probation_until`, and every state but `pending`, `left`
/// and `banned` needs `joined_at`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MemberRecord {
    /// Host-assigned, community-scoped id.
    pub member_id: MemberId,
    /// Hash of the member key; unique per community, the key of bans. The key itself (a
    /// ~2 KB composite public key, ADR-0011) is written with the row but read only where it
    /// is needed ([`crate::repo::members::key`]), not with every load.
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
    /// Its invitation's stricter admission settings (§8.6).
    pub admission: AdmissionOverride,
}

impl MemberRecord {
    /// A `pending` member with every optional field empty.
    #[must_use]
    pub const fn pending(
        member_id: MemberId,
        member_key_hash: [u8; 32],
        requested_at: u64,
    ) -> Self {
        Self {
            member_id,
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
            admission: AdmissionOverride::NONE,
        }
    }
}
