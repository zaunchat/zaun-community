//! What the membership timers write besides the state: the audit entry and the
//! `membership.updated` event, without a command context.

use rusqlite::Connection;
use serde_json::Value;
use zaun_community_protocol::bits::Permissions;
use zaun_community_protocol::event::{Event, MembershipUpdated};
use zaun_community_protocol::ids::{AuditId, CommunityId, MemberId};
use zaun_community_protocol::model::MembershipState as S;

use crate::repo::audit::{self, AuditRecord};
use crate::repo::{counters, events};
use crate::service::{Audience, ServiceError, event_envelope, resolve_audience};

/// An audit entry of a host timer about member `m`: no actor, because the host itself acted
/// (§8.8: `actor_id` null; `audit_log.actor_member_id` NULL, `schema.md`).
pub(super) fn host_audit(
    tx: &Connection,
    c: CommunityId,
    m: MemberId,
    action: &'static str,
    change: &Value,
    now: u64,
) -> Result<(), ServiceError> {
    let rec = AuditRecord {
        audit_id: AuditId::random()?,
        actor: None,
        action,
        target_kind: "member",
        target_id: Some(m.as_bytes().to_vec()),
        channel_id: None,
        reason: None,
        changes: change.to_string(),
    };
    Ok(audit::insert(tx, c, &rec, now)?)
}

/// `membership.updated` (host-initiated, `actor_id` null) to the subject (when `subject`)
/// and to members with `APPROVE_MEMBERS` or `KICK_MEMBERS`.
pub(super) fn notify(
    tx: &Connection,
    c: CommunityId,
    m: MemberId,
    subject: bool,
    state: S,
    now: u64,
) -> Result<(), ServiceError> {
    let mut list = if subject { vec![m] } else { Vec::new() };
    for bits in [Permissions::APPROVE_MEMBERS, Permissions::KICK_MEMBERS] {
        list.extend(resolve_audience(tx, c, &Audience::Permission(bits), now)?);
    }
    list.sort_unstable();
    list.dedup();
    let recipients = resolve_audience(tx, c, &Audience::Members(list), now)?;
    if recipients.is_empty() {
        return Ok(());
    }
    let event = Event::MembershipUpdated(MembershipUpdated {
        member_id: m,
        state,
        until: None,
    });
    let json = event_envelope(&event, c, None, "member", now, None)?;
    let id = events::insert(tx, c, None, event.name(), &json, now)?;
    for r in recipients {
        let seq = counters::next_member(tx, c, r)?;
        events::journal(tx, c, r, seq, id)?;
    }
    Ok(())
}
