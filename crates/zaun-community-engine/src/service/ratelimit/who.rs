//! Who a charge counts against: the scope keys of the layered limiter (specification §12).

use zaun_community_protocol::envelope::{RateScope, Reason};

use crate::prelude::*;

/// Who a charge counts against.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Who {
    /// One transport connection (unbound connections).
    Connection(i64),
    /// One member.
    Member(CommunityId, MemberId),
    /// One member's `voice.keys`, a budget of its own inside `voice` (each fans out to every
    /// participant).
    MemberKeys(CommunityId, MemberId),
    /// One member's `voice.signal`s to one other participant.
    MemberTarget(CommunityId, MemberId, MemberId),
    /// One member's `voice.keys.request`s to one other participant (each makes it resend).
    MemberKeysRequest(CommunityId, MemberId, MemberId),
    /// One member's upload bytes, in MiB.
    MemberBytes(CommunityId, MemberId),
    /// One invitation, by its secret hash.
    Invite([u8; 32]),
    /// One channel.
    Channel(CommunityId, ChannelId),
    /// One community.
    Community(CommunityId),
    /// One community's upload bytes, in MiB.
    CommunityBytes(CommunityId),
    /// One community's probation members together: a slice of each community aggregate
    /// (`Rules::get` derives it), so a probation raid leaves the rest intact (F6).
    Probation(CommunityId),
    /// One bot's own budgets beyond its member buckets: what it posts, deletes, pins and
    /// reacts, and its commands, over an hour (a bot never sleeps).
    Bot(CommunityId, MemberId),
    /// One bot's edits, a budget of their own (a bot updates a message as a person types).
    BotEdits(CommunityId, MemberId),
    /// Every bot of the host together: a share of each host-wide budget (`bots_host_pct`),
    /// so bots cannot starve members.
    Bots,
    /// The whole host.
    Host,
}

impl Who {
    /// The rule-name prefix.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Connection(_) => "connection",
            Self::Member(..) => "member",
            Self::MemberKeys(..) => "member_keys",
            Self::MemberTarget(..) => "member_target",
            Self::MemberKeysRequest(..) => "member_keys_request",
            Self::MemberBytes(..) => "member_bytes",
            Self::Invite(_) => "invite",
            Self::Channel(..) => "channel",
            Self::Community(_) => "community",
            Self::CommunityBytes(_) => "community_bytes",
            Self::Probation(_) => "probation",
            Self::Bot(..) => "bot",
            Self::BotEdits(..) => "bot_edits",
            Self::Bots => "bots",
            Self::Host => "host",
        }
    }

    /// The `RATE_LIMITED` scope.
    #[must_use]
    pub const fn scope(self) -> RateScope {
        match self {
            Self::Connection(_) => RateScope::Connection,
            Self::Member(..)
            | Self::MemberKeys(..)
            | Self::MemberTarget(..)
            | Self::MemberKeysRequest(..)
            | Self::MemberBytes(..)
            | Self::Bot(..)
            | Self::BotEdits(..) => RateScope::Member,
            Self::Invite(_) => RateScope::Invite,
            Self::Channel(..) => RateScope::Channel,
            Self::Community(_) | Self::CommunityBytes(_) | Self::Probation(_) => {
                RateScope::Community
            }
            Self::Bots | Self::Host => RateScope::Host,
        }
    }

    /// The `reason` of a refusal by this key's bucket: a bot's own budgets and the bots'
    /// share of the host say `bot_budget`.
    #[must_use]
    pub const fn reason(self) -> Option<Reason> {
        match self {
            Self::Bot(..) | Self::BotEdits(..) | Self::Bots => Some(Reason::BotBudget),
            _ => None,
        }
    }

    /// Whether this is the sender itself (a connection or a member), whose hints, strikes
    /// and cooldowns `offenders.rs` keeps.
    #[must_use]
    pub const fn is_sender(self) -> bool {
        matches!(self, Self::Connection(_) | Self::Member(..))
    }

    /// Whether this is one of the sender's own buckets, which its standing scales.
    #[must_use]
    pub const fn is_own(self) -> bool {
        matches!(
            self,
            Self::Connection(_)
                | Self::Member(..)
                | Self::MemberBytes(..)
                | Self::Bot(..)
                | Self::BotEdits(..)
        )
    }

    /// A short label for the operator's log: the scope and 8 characters of each id.
    #[must_use]
    pub fn short(self) -> String {
        fn s(id: impl std::fmt::Display) -> String {
            id.to_string().chars().take(8).collect()
        }
        match self {
            Self::Connection(id) => format!("connection {id}"),
            Self::Member(c, m) => format!("member {}/{}", s(c), s(m)),
            Self::Bot(c, m) | Self::BotEdits(c, m) => {
                format!("{} {}/{}", self.name(), s(c), s(m))
            }
            other => other.name().to_owned(),
        }
    }
}
