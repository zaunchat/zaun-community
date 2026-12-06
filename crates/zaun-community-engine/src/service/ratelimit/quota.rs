//! Persisted admission and creation quotas (`schema.md` "Rate limits", `rate_counters`):
//! fixed hour or day windows that survive restarts. Checked before the handler runs and
//! counted after it succeeds, both inside the command's transaction.

use rusqlite::{Connection, OptionalExtension, params};
use zaun_community_protocol::envelope::{ErrorBody, RateCategory, RateScope};
use zaun_community_protocol::ids::{CommunityId, HostId, InviteId};

use crate::service::ratelimit::bucket::Rule;
use crate::service::ratelimit::rules::Rules;

const HOUR: u64 = 3_600_000;
/// Windows older than this are deleted (`schema.md`, retention).
const KEEP_MS: u64 = 48 * HOUR;

/// One persisted quota.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Quota {
    /// `community.create` on this host (`CreationPolicy::Open`).
    CreateHost,
    /// Admissions to a community per hour: the policy's `join_rate`.
    Community(CommunityId, u32, RateCategory),
    /// Redemptions of one invitation per hour.
    Invite(InviteId),
    /// `membership.request` on this host per hour.
    RequestHost,
}

impl Quota {
    const fn scope(self) -> &'static str {
        match self {
            Self::CreateHost => "community_create_host",
            Self::Community(..) => "admission_community",
            Self::Invite(_) => "admission_invite",
            Self::RequestHost => "membership_request_host",
        }
    }

    fn key(self, host: HostId) -> Vec<u8> {
        match self {
            Self::CreateHost | Self::RequestHost => host.as_bytes().to_vec(),
            Self::Community(c, ..) => c.as_bytes().to_vec(),
            Self::Invite(i) => i.as_bytes().to_vec(),
        }
    }

    fn rule(self, rules: &Rules) -> Option<Rule> {
        match self {
            Self::Community(_, per_hour, _) => Some(Rule::new(per_hour, HOUR)),
            other => rules.quota(other.scope()),
        }
    }

    const fn error(self) -> (RateScope, RateCategory) {
        match self {
            Self::CreateHost => (RateScope::Host, RateCategory::CommunityCreate),
            Self::Community(_, _, k) => (RateScope::Community, k),
            Self::Invite(_) => (RateScope::Invite, RateCategory::InviteRedeem),
            Self::RequestHost => (RateScope::Host, RateCategory::MembershipRequest),
        }
    }
}

fn window(rule: Rule, now: u64) -> u64 {
    now - now % rule.window_ms.max(1)
}

fn int(v: u64) -> rusqlite::Result<i64> {
    i64::try_from(v).map_err(|e| rusqlite::Error::ToSqlConversionFailure(Box::new(e)))
}

/// `Ok(Err(RATE_LIMITED))` when quota `q` is used up in the current window.
///
/// # Errors
/// SQLite errors.
pub fn check(
    tx: &Connection,
    q: Quota,
    rules: &Rules,
    host: HostId,
    now: u64,
) -> rusqlite::Result<Result<(), ErrorBody>> {
    let Some(rule) = q.rule(rules) else {
        return Ok(Ok(()));
    };
    let start = window(rule, now);
    let used: i64 = tx
        .query_row(
            "SELECT count FROM rate_counters WHERE scope = ?1 AND scope_key = ?2 \
             AND window_start = ?3",
            params![q.scope(), q.key(host), int(start)?],
            |row| row.get(0),
        )
        .optional()?
        .unwrap_or(0);
    if used < i64::from(rule.burst) {
        return Ok(Ok(()));
    }
    let (scope, category) = q.error();
    let wait = start
        .saturating_add(rule.window_ms)
        .saturating_sub(now)
        .max(1);
    Ok(Err(ErrorBody::rate_limited(wait, scope, Some(category))))
}

/// Counts one use of quota `q`.
///
/// # Errors
/// SQLite errors.
pub fn add(
    tx: &Connection,
    q: Quota,
    rules: &Rules,
    host: HostId,
    now: u64,
) -> rusqlite::Result<()> {
    let Some(rule) = q.rule(rules) else {
        return Ok(());
    };
    tx.execute(
        "INSERT INTO rate_counters (scope, scope_key, window_start, count) VALUES (?1, ?2, ?3, 1) \
         ON CONFLICT (scope, scope_key, window_start) DO UPDATE SET count = count + 1",
        params![q.scope(), q.key(host), int(window(rule, now))?],
    )?;
    Ok(())
}

/// Deletes windows older than 48 h.
///
/// # Errors
/// SQLite errors.
pub fn prune(tx: &Connection, now: u64) -> rusqlite::Result<()> {
    tx.execute(
        "DELETE FROM rate_counters WHERE window_start < ?1",
        [int(now.saturating_sub(KEEP_MS))?],
    )?;
    Ok(())
}
