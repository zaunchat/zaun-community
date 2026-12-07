//! The active lockdown's command-checked restrictions, for the handlers that enforce them
//! (specification §8.10, permissions §3.3): `pause_joins` and `require_approval` (admission:
//! `invite.redeem`, `membership.request`), `disable_invite_redeem` (`invite.redeem`) and
//! `restrict_expensive` ([`expensive_cut`], [`member_page_limit`]). The permission-bit
//! restrictions are already applied by the resolver, and the forced slowmode by
//! `message.send` through [`crate::service::Actor::forced_slowmode_s`].
//!
//! `restrict_expensive` (specification §8.10) binds every member but the owner and the
//! holders of `BAN_MEMBERS` or `MANAGE_SAFETY` (S11), administrators without them included:
//! - `message.history` serves only sequences above `head − EXPENSIVE_HISTORY_DEPTH`, and
//!   refuses a request that starts beyond that line with `FORBIDDEN{reason:"lockdown"}`;
//! - the channel streams of `sync.events` and `sync.resume` treat that line as the end of the
//!   retained range (`RESYNC_REQUIRED` / a `resync` entry);
//! - `member.list` serves only its first page, of at most `EXPENSIVE_MEMBER_PAGE` members;
//!   `after` is refused with `FORBIDDEN{reason:"lockdown"}`.

use rusqlite::Connection;
use zaun_community_protocol::permissions::{
    EXPENSIVE_HISTORY_DEPTH, EXPENSIVE_MEMBER_PAGE, LockdownRestrictions,
};

use crate::prelude::*;
use crate::repo::audit::active_lockdown;

/// Whether `restrict_expensive` binds `actor` at `now` (owner, `BAN_MEMBERS` and
/// `MANAGE_SAFETY` holders exempt).
#[must_use]
fn binds(actor: &Actor, now: u64) -> bool {
    actor.lockdown.is_some_and(|l| {
        let cp = actor.resolver(now).community().effective;
        l.limits_expensive(actor.is_owner, cp, now)
    })
}

/// Whether `restrict_expensive` binds `actor` at `now`: then `message.search`, which reads
/// every channel's whole history, is refused (§8.5).
#[must_use]
pub(crate) fn restricts_expensive(actor: &Actor, now: u64) -> bool {
    binds(actor, now)
}

/// The channel sequence at or below which `restrict_expensive` hides history from `actor`
/// in a channel whose head is `head`; `None` when the restriction does not bind it or the
/// channel is shallower than the line (nothing is withheld).
#[must_use]
pub(crate) fn expensive_cut(actor: &Actor, head: u64, now: u64) -> Option<u64> {
    let cut = head.saturating_sub(EXPENSIVE_HISTORY_DEPTH);
    (cut > 0 && binds(actor, now)).then_some(cut)
}

/// The `member.list` page size for `actor`: `limit`, or at most [`EXPENSIVE_MEMBER_PAGE`]
/// under `restrict_expensive`.
///
/// # Errors
/// `FORBIDDEN{reason:"lockdown"}` when the restriction binds `actor` and `paging` (the
/// request has `after`).
pub(crate) fn member_page_limit(
    actor: &Actor,
    limit: u32,
    paging: bool,
    now: u64,
) -> Result<u32, ErrorBody> {
    if !binds(actor, now) {
        return Ok(limit);
    }
    if paging {
        return Err(lockdown_denial());
    }
    Ok(limit.min(EXPENSIVE_MEMBER_PAGE))
}

/// `FORBIDDEN{reason:"lockdown"}` without `missing`: no permission bit lifts it.
#[must_use]
pub(crate) fn lockdown_denial() -> ErrorBody {
    ErrorBody::forbidden(None, Some(Reason::Lockdown))
}

/// The restrictions of `community`'s lockdown in force at `now`; empty when none is active
/// (never enabled, disabled or expired, even before the timer has ended the row).
///
/// They bind administrators; only the owner is exempt (ADR-0016), and admission restrictions
/// bind joiners, who are never the owner.
///
/// # Errors
/// SQLite errors.
// Called by the admission and expensive-operation handlers (see the module docs).
#[allow(dead_code)]
pub(crate) fn active_restrictions(
    tx: &Connection,
    community: CommunityId,
    now: u64,
) -> rusqlite::Result<LockdownRestrictions> {
    Ok(active_lockdown(tx, community, now)?
        .map_or(LockdownRestrictions::empty(), |(l, _)| l.restrictions))
}
