//! The lockdown as each viewer sees it (specification §8.10, §9.2): the full form for
//! `MANAGE_SAFETY` holders, the public form for everyone else, and the
//! `moderation.lockdown.updated` announcement.

use rusqlite::Connection;
use zaun_community_protocol::bits::Permissions;
use zaun_community_protocol::command::object::{Lockdown, LockdownPublic, LockdownView};
use zaun_community_protocol::event::Event;
use zaun_community_protocol::ids::{CommunityId, MemberId};
use zaun_community_protocol::permissions::LockdownRestrictions as L;

use crate::service::moderation::lock_emit::{Groups, to_members};
use crate::service::moderation::lock_map::{affecting, wire};
use crate::service::moderation::mod_lockdowns::LockdownRow;
use crate::service::{Actor, Audience, ServiceError, resolve_audience};

/// The full form.
#[must_use]
pub(super) fn full(row: &LockdownRow) -> Lockdown {
    Lockdown {
        lockdown_id: row.id,
        restrictions: wire(row.flags),
        forced_slowmode_s: (row.forced_slowmode_s > 0).then_some(row.forced_slowmode_s),
        newcomer_window_s: row
            .flags
            .contains(L::RESTRICT_NEWCOMERS)
            .then_some(row.newcomer_window_s),
        expires_at: row.expires_at,
        reason: row.reason.clone(),
        actor_id: row.actor,
    }
}

/// The inactive public form, sent to everyone on disable and expiry.
#[must_use]
pub(super) const fn inactive() -> LockdownPublic {
    LockdownPublic {
        active: false,
        restrictions_affecting_you: Vec::new(),
        expires_at: None,
    }
}

/// `row` as `viewer` sees it at `now`.
#[must_use]
pub(super) fn view_for(row: &LockdownRow, viewer: &Actor, now: u64) -> LockdownView {
    if manages_safety(viewer, now) {
        LockdownView::Full(full(row))
    } else {
        LockdownView::Public(LockdownPublic {
            active: true,
            restrictions_affecting_you: affecting(row, viewer, now),
            expires_at: Some(row.expires_at),
        })
    }
}

/// Whether `viewer` holds `MANAGE_SAFETY` (community-wide, effective).
#[must_use]
pub(super) fn manages_safety(viewer: &Actor, now: u64) -> bool {
    viewer
        .resolver(now)
        .community()
        .has(Permissions::MANAGE_SAFETY)
}

/// Appends `moderation.lockdown.updated` to every admitted member's stream: with `row`, each
/// member's view of it; with `None` (disabled or expired), the inactive public form to all.
/// `actor` (the moderator) is the envelope's `actor_id` only for full-form recipients.
// SPEC: the public form carries no `actor_id` (§8.10), so the envelope of a public-form event
// does not name the moderator either; it is `null` as for host-initiated events.
///
/// # Errors
/// SQLite or serialisation errors (`INTERNAL`).
pub(super) fn announce(
    tx: &Connection,
    c: CommunityId,
    now: u64,
    actor: Option<MemberId>,
    row: Option<&LockdownRow>,
) -> Result<(), ServiceError> {
    let everyone = resolve_audience(tx, c, &Audience::Admitted { except: None }, now)?;
    let Some(row) = row else {
        let event = Event::LockdownUpdated(LockdownView::Public(inactive()));
        return to_members(tx, c, now, None, &event, &everyone);
    };
    let mut groups = Groups::new();
    for m in everyone {
        if let Some(viewer) = Actor::load(tx, c, m, now)? {
            groups.add(m, view_for(row, &viewer, now))?;
        }
    }
    let by = |v: &LockdownView| actor.filter(|_| matches!(v, LockdownView::Full(_)));
    groups.emit(tx, c, now, by, Event::LockdownUpdated)
}
