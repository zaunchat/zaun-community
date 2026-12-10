//! The sender's standing as the rate plan sees it (specification §12, F6): moderators are
//! never starved by community aggregates a raid can drain, probation members share a slice,
//! moderation commands have a budget of their own, and each member's own content budgets
//! scale with its tier (`trust.rs`). Hosted bots are members here: a bot holding a moderation
//! bit is treated as a moderator.

use rusqlite::Connection;
use zaun_community_protocol::command::Command as C;
use zaun_community_protocol::envelope::RateCategory as K;
use zaun_community_protocol::model::MembershipState;

use crate::prelude::*;
use crate::repo::messages;
use crate::service::ratelimit::abuse::AbuseConfig;
use crate::service::ratelimit::trust::Tier;
use crate::service::ratelimit::weigh;

/// Holding any of these makes a member a moderator for the rate plan.
pub const MODERATION_BITS: Permissions = Permissions::KICK_MEMBERS
    .union(Permissions::BAN_MEMBERS)
    .union(Permissions::TIMEOUT_MEMBERS)
    .union(Permissions::MANAGE_MESSAGES)
    .union(Permissions::MANAGE_SAFETY)
    .union(Permissions::APPROVE_MEMBERS);

/// The categories whose community aggregate a moderator is not charged: a raid of fresh
/// accounts can drain them, and the moderator must still read and speak.
pub const MODERATOR_SPARED: [K; 5] = [K::History, K::Search, K::Sync, K::Messages, K::Profile];

/// The probation slice: this fraction (1/n) of each community aggregate's burst.
pub const PROBATION_SHARE: u32 = 4;

/// Who sent a command, beyond its scope keys.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Standing {
    /// Holds a [`MODERATION_BITS`] bit in `cp` (the owner holds all).
    pub moderator: bool,
    /// Is in `probation`.
    pub probation: bool,
    /// The command acts on another member's content or profile: a `message.delete` of
    /// another member's message, or a `member.update` of another member's display name.
    pub on_other: bool,
    /// Is the owner: never cools down and is never shed.
    pub owner: bool,
    /// Its share of its own content budgets, percent (`trust.rs`).
    pub pct: u16,
    /// Members of the community online now (a message's fan-out).
    pub live: u32,
}

impl Default for Standing {
    fn default() -> Self {
        Self {
            moderator: false,
            probation: false,
            on_other: false,
            owner: false,
            pct: 100,
            live: 0,
        }
    }
}

impl Standing {
    /// The standing of `actor` (none when unbound) sending `cmd` at `now`; `raid` when its
    /// community is under a raid. A `message.delete` of a message that is not found counts as
    /// one's own.
    ///
    /// # Errors
    /// SQLite errors.
    pub fn of(
        tx: &Connection,
        actor: Option<&Actor>,
        cmd: &C,
        now: u64,
        (cfg, raid): (&AbuseConfig, bool),
    ) -> rusqlite::Result<Self> {
        let Some(a) = actor else {
            return Ok(Self::default());
        };
        let cp = a.resolver(now).community().effective;
        let on_other = match cmd {
            C::MessageDelete(b) => {
                messages::get(tx, a.community, b.message_id)?.is_some_and(|m| m.author != a.id())
            }
            C::MemberUpdate(b) => b.member_id != a.id(),
            _ => false,
        };
        let moderator = a.is_owner || cp.intersects(MODERATION_BITS);
        Ok(Self {
            moderator,
            probation: a.state() == MembershipState::Probation,
            on_other,
            owner: a.is_owner,
            pct: Tier::of(a, moderator, cfg, now).pct(cfg, raid),
            live: 0,
        })
    }

    /// The host tokens of one of this sender's messages: by its community's fan-out.
    #[must_use]
    pub const fn host_weight(&self) -> u32 {
        weigh::host(self.live)
    }
}

/// Whether `cmd` costs `moderation` (§12): kick, ban, unban, timeout, role assignment,
/// lockdown, reports, approval and rejection, a bulk deletion, deleting another member's
/// message and renaming another member (which every online member is told about, so it is never free).
#[must_use]
pub fn is_moderation(cmd: &C, standing: Standing) -> bool {
    match cmd {
        C::MessageDelete(_) | C::MemberUpdate(_) => standing.on_other,
        C::MemberKick(_)
        | C::MessageBulkDelete(_)
        | C::MemberBan(_)
        | C::MemberUnban(_)
        | C::MemberTimeout(_)
        | C::MemberRolesUpdate(_)
        | C::LockdownGet(_)
        | C::LockdownEnable(_)
        | C::LockdownDisable(_)
        | C::ReportCreate(_)
        | C::ReportList(_)
        | C::ReportGet(_)
        | C::ReportReview(_)
        | C::ReportResolve(_)
        | C::MembershipApprove(_)
        | C::MembershipReject(_)
        | C::MemberAvatarReset(_)
        | C::AutomodRulesList(_)
        | C::AutomodRulesCreate(_)
        | C::AutomodRulesUpdate(_)
        | C::AutomodRulesDelete(_) => true,
        _ => false,
    }
}
