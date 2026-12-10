//! A member's standing as its own buckets see it (governance §5 "Progressive trust",
//! specification §12): new members get a smaller share of the content budgets, trusted ones a
//! larger one, and the owner the largest. A role a moderator gave lifts a member out of `New`.
//! Only the member's own buckets scale; the channel, community and host aggregates are the
//! same for everyone.

use zaun_community_protocol::envelope::RateCategory as K;
use zaun_community_protocol::model::MembershipState;

use crate::service::Actor;
use crate::service::ratelimit::abuse::AbuseConfig;

/// The categories a member's standing scales: what it posts, never what it reads (a new
/// member's first load is the heaviest it will ever make), nor its profile or how many files
/// it attaches (a newcomer sets a name, a picture and a status, and drops a few photos at
/// once). Its upload bytes scale too (`member_bytes`).
pub const CONTENT: [K; 6] = [
    K::Messages,
    K::Reactions,
    K::Mentions,
    K::Interactions,
    K::Dms,
    K::Attachments,
];

/// Where a member stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tier {
    /// In probation, or joined less than `new_member_ms` ago without a role.
    New,
    /// Everyone else.
    Member,
    /// Joined `trusted_after_ms` ago or more, holds a moderation bit, or is a bot.
    Trusted,
    /// The owner.
    Owner,
}

impl Tier {
    /// The tier of `a` at `now`; `moderator` when it holds a moderation bit.
    #[must_use]
    pub fn of(a: &Actor, moderator: bool, cfg: &AbuseConfig, now: u64) -> Self {
        if a.is_owner {
            return Self::Owner;
        }
        let age = a.member.joined_at.map_or(0, |j| now.saturating_sub(j));
        if moderator || a.member.bot_id.is_some() {
            return Self::Trusted;
        }
        let probation = a.state() == MembershipState::Probation;
        if probation || (age < cfg.new_member_ms && a.roles.is_empty()) {
            return Self::New;
        }
        if age >= cfg.trusted_after_ms {
            return Self::Trusted;
        }
        Self::Member
    }

    /// This tier's share of the content budgets, percent; `raid` when the community is under
    /// a raid.
    #[must_use]
    pub const fn pct(self, cfg: &AbuseConfig, raid: bool) -> u16 {
        match self {
            Self::New if raid => cfg.raid_new_pct,
            Self::New => cfg.new_pct,
            Self::Member => 100,
            Self::Trusted => cfg.trusted_pct,
            Self::Owner => cfg.owner_pct,
        }
    }
}
