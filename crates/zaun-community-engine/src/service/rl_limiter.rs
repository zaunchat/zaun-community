//! The layered in-memory limiter (ADR-0016 §7, specification §12): one bucket per (scope
//! key, category). Keys are connection ids, member ids, invitation secret hashes, channel,
//! community and host: never IP addresses or client fingerprints.

use std::collections::HashMap;

use zaun_community_protocol::envelope::{ErrorBody, RateCategory, RateScope};
use zaun_community_protocol::ids::{ChannelId, CommunityId, MemberId};

use crate::pipeline::guard::rl_bucket::{Bucket, Rule};
use crate::pipeline::guard::rl_rules::Rules;

/// Buckets kept before idle ones are dropped.
const SWEEP_AT: usize = 50_000;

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
    /// One invitation, by its secret hash.
    Invite([u8; 32]),
    /// One channel.
    Channel(CommunityId, ChannelId),
    /// One community.
    Community(CommunityId),
    /// One community's probation members together: a slice of each community aggregate
    /// ([`Rules::get`] derives it), so a probation raid leaves the rest intact (F6).
    Probation(CommunityId),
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
            Self::Invite(_) => "invite",
            Self::Channel(..) => "channel",
            Self::Community(_) => "community",
            Self::Probation(_) => "probation",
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
            | Self::MemberKeysRequest(..) => RateScope::Member,
            Self::Invite(_) => RateScope::Invite,
            Self::Channel(..) => RateScope::Channel,
            Self::Community(_) | Self::Probation(_) => RateScope::Community,
            Self::Host => RateScope::Host,
        }
    }
}

/// `n` tokens of `category` against `who`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Charge {
    /// The scope key.
    pub who: Who,
    /// The category.
    pub category: RateCategory,
    /// Tokens.
    pub n: u32,
}

/// The buckets and the rules in force.
#[derive(Debug, Default)]
pub struct Limiter {
    /// The rules.
    pub rules: Rules,
    buckets: HashMap<(Who, RateCategory), Bucket>,
}

impl Limiter {
    /// Takes every charge, or none: the first that does not fit gives `RATE_LIMITED`.
    ///
    /// # Errors
    /// `RATE_LIMITED{retry_after_ms, scope, category}`.
    pub fn charge(&mut self, charges: &[Charge], now: u64) -> Result<(), ErrorBody> {
        let mut taken = Vec::with_capacity(charges.len());
        for c in charges {
            let Some(rule) = self.rules.get(c.who.name(), c.category) else {
                continue;
            };
            let key = (c.who, c.category);
            let bucket = self.buckets.get(&key).copied().unwrap_or_default();
            match bucket.take(rule, c.n, now) {
                Ok(next) => taken.push((key, next)),
                Err(wait) => {
                    return Err(ErrorBody::rate_limited(
                        wait,
                        c.who.scope(),
                        Some(c.category),
                    ));
                }
            }
        }
        for (key, bucket) in taken {
            self.buckets.insert(key, bucket);
        }
        if self.buckets.len() > SWEEP_AT {
            self.sweep(now);
        }
        Ok(())
    }

    /// Drops buckets that are full again.
    pub fn sweep(&mut self, now: u64) {
        self.buckets.retain(|_, b| !b.idle(now));
    }

    /// Sets a rule (see [`Rules::set`]).
    pub fn set(&mut self, name: &str, burst: u32, window_ms: u64) -> bool {
        self.rules.set(name, Rule::new(burst, window_ms))
    }
}
