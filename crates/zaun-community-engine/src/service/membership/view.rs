//! Shared pieces of the membership handlers: the member object as moderators see it, the
//! `membership.updated` audience and the target lookup.

use rusqlite::Connection;
use zaun_community_protocol::bits::Permissions;
use zaun_community_protocol::command::object::{Admission, AdmissionVia, Member};
use zaun_community_protocol::envelope::ErrorBody;
use zaun_community_protocol::event::{Event, MembershipUpdated};
use zaun_community_protocol::ids::{CommunityId, MemberId};
use zaun_community_protocol::model::MembershipState;

use crate::repo::members::MemberRecord;
use crate::service::common::views;
use crate::service::{Actor, Audience, Ctx, ServiceError, resolve_audience};

/// How `r` was admitted (§8.3), for `APPROVE_MEMBERS` viewers.
#[must_use]
pub(crate) const fn admission(r: &MemberRecord) -> Admission {
    Admission {
        via: if r.invited_by_invite.is_some() {
            AdmissionVia::Invite
        } else {
            AdmissionVia::Request
        },
        invite_id: r.invited_by_invite,
        sponsored_by: r.sponsor_member_id,
        approved_by: r.approved_by,
    }
}

/// The member object for a moderator: with `state` and `admission`.
///
/// # Errors
/// SQLite errors.
pub(crate) fn moderated(
    tx: &Connection,
    c: CommunityId,
    r: &MemberRecord,
) -> rusqlite::Result<Member> {
    let mut m = views::member(tx, c, r, false)?;
    m.state = Some(r.state);
    m.admission = Some(admission(r));
    Ok(m)
}

/// The subject of a membership command: `NOT_FOUND` when it does not exist.
///
/// # Errors
/// `NOT_FOUND`, `NOT_BOUND`, SQLite errors.
pub(crate) fn target(ctx: &Ctx<'_>, m: MemberId) -> Result<Actor, ServiceError> {
    let c = ctx.community()?;
    Actor::load(ctx.tx, c, m, ctx.now_ms)?.ok_or_else(|| ErrorBody::not_found().into())
}

/// `membership.updated` goes to the subject and to members with `APPROVE_MEMBERS` or
/// `KICK_MEMBERS` (§9.2): one deduplicated list.
///
/// # Errors
/// SQLite errors.
pub(crate) fn updated_audience(
    tx: &Connection,
    c: CommunityId,
    subject: MemberId,
    now: u64,
) -> rusqlite::Result<Audience> {
    let mut list = vec![subject];
    for bits in [Permissions::APPROVE_MEMBERS, Permissions::KICK_MEMBERS] {
        list.extend(resolve_audience(tx, c, &Audience::Permission(bits), now)?);
    }
    list.sort_unstable();
    list.dedup();
    Ok(Audience::Members(list))
}

/// Emits `membership.updated {member_id, state, until?}`.
///
/// # Errors
/// SQLite or serialisation errors.
pub(crate) fn emit_updated(
    ctx: &mut Ctx<'_>,
    subject: MemberId,
    state: MembershipState,
    until: Option<u64>,
) -> Result<(), ServiceError> {
    let c = ctx.community()?;
    let audience = updated_audience(ctx.tx, c, subject, ctx.now_ms)?;
    ctx.emit_member(
        &audience,
        &Event::MembershipUpdated(MembershipUpdated {
            member_id: subject,
            state,
            until,
        }),
    )
}
