//! The member object as a viewer sees it (specification §8.3) and the target of a member
//! command.

use rusqlite::Connection;
use zaun_community_protocol::command::object::{Admission, AdmissionVia, Member};
use zaun_community_protocol::model::MembershipState as S;
use zaun_community_protocol::permissions::{ConflictReason, Refusal};

use crate::prelude::*;
use crate::repo::members::{MemberRecord, roles as member_roles};
use crate::service::resolve_audience;

/// What a viewer may see of other members (§8.3).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Viewer {
    /// The viewer; `None` for the public form (live events).
    pub id: Option<MemberId>,
    /// `TIMEOUT_MEMBERS`: sees `timeout_until`.
    pub timeouts: bool,
    /// `APPROVE_MEMBERS` or `KICK_MEMBERS`: sees `state`.
    pub states: bool,
    /// `APPROVE_MEMBERS`: sees `admission` and `pending` members.
    pub admissions: bool,
}

impl Viewer {
    /// The bound actor as a viewer.
    ///
    /// # Errors
    /// `NOT_BOUND`.
    pub fn of(ctx: &Ctx<'_>) -> Result<Self, ServiceError> {
        let cp = ctx.cp()?;
        Ok(Self {
            id: Some(ctx.actor()?.id()),
            timeouts: cp.has(Permissions::TIMEOUT_MEMBERS),
            states: cp.has(Permissions::APPROVE_MEMBERS) || cp.has(Permissions::KICK_MEMBERS),
            admissions: cp.has(Permissions::APPROVE_MEMBERS),
        })
    }

    /// The form every member may see.
    pub const PUBLIC: Self = Self {
        id: None,
        timeouts: false,
        states: false,
        admissions: false,
    };
}

/// The member object of `r` as `viewer` sees it.
///
/// # Errors
/// SQLite errors.
pub fn object(
    conn: &Connection,
    c: CommunityId,
    r: &MemberRecord,
    viewer: Viewer,
) -> rusqlite::Result<Member> {
    let own = viewer.id == Some(r.member_id);
    let admission = viewer.admissions.then(|| Admission {
        via: if r.invited_by_invite.is_some() {
            AdmissionVia::Invite
        } else {
            AdmissionVia::Request
        },
        invite_id: r.invited_by_invite,
        sponsored_by: r.sponsor_member_id,
        approved_by: r.approved_by,
    });
    let (status_text, status_emoji, status_expires_at) =
        crate::service::presence::timers::fields(conn, c, r.member_id)?;
    Ok(Member {
        member_id: r.member_id,
        display_name: r.nickname.clone().unwrap_or_default(),
        role_ids: member_roles::list(conn, c, r.member_id)?,
        joined_at: r.joined_at.unwrap_or(r.requested_at),
        timeout_until: (own || viewer.timeouts)
            .then_some(r.timeout_until)
            .flatten(),
        state: (own || viewer.states).then_some(r.state),
        admission,
        note: None,
        bot_id: r.bot_id,
        status_text,
        status_emoji,
        status_expires_at,
        avatar: crate::repo::members::avatar::get(conn, c, r.member_id)?,
        bio: crate::repo::members::profile::bio(conn, c, r.member_id)?,
        banner: crate::repo::members::profile::banner(conn, c, r.member_id)?,
        banner_focus: crate::repo::members::profile::banner_focus(conn, c, r.member_id)?,
        voice_channel_id: None,
    })
}

/// Whether `viewer` may see `r` at all, as [`target`] decides: not after leaving or a ban,
/// and `pending` only with `APPROVE_MEMBERS`.
#[must_use]
pub const fn visible(r: &MemberRecord, viewer: Viewer) -> bool {
    match r.state {
        S::Left | S::Banned => false,
        S::Pending => viewer.admissions,
        S::Probation | S::Active | S::Suspended => true,
    }
}

/// Loads member `m` in any state; `NOT_FOUND` when it does not exist.
///
/// # Errors
/// `NOT_FOUND`, `INTERNAL`.
pub fn load(ctx: &Ctx<'_>, m: MemberId) -> Result<Actor, ServiceError> {
    Actor::load(ctx.tx, ctx.community()?, m, ctx.now_ms)?
        .ok_or_else(|| ErrorBody::not_found().into())
}

/// Loads member `m` as the actor may see it: `NOT_FOUND` for members that left or were
/// banned, and for `pending` ones unless the actor holds `APPROVE_MEMBERS` (§8.3).
///
/// # Errors
/// `NOT_FOUND`, `INTERNAL`.
pub fn target(ctx: &Ctx<'_>, m: MemberId) -> Result<Actor, ServiceError> {
    let t = load(ctx, m)?;
    let visible = match t.state() {
        S::Left | S::Banned => false,
        S::Pending => Viewer::of(ctx)?.admissions,
        S::Probation | S::Active | S::Suspended => true,
    };
    if visible {
        Ok(t)
    } else {
        Err(ErrorBody::not_found().into())
    }
}

/// A reason-less `CONFLICT` unless `t` is `probation`, `active` or `suspended`.
///
/// # Errors
/// `CONFLICT`.
pub fn require_member(ctx: &Ctx<'_>, t: &Actor) -> Result<(), ServiceError> {
    match t.state() {
        S::Probation | S::Active | S::Suspended => Ok(()),
        _ => Err(ctx.refuse(&Refusal::Conflict(ConflictReason::WrongState))),
    }
}

/// `subject` (when given) plus the admitted members holding any of `bits`, by id.
///
/// # Errors
/// SQLite errors.
pub fn with_holders(
    ctx: &Ctx<'_>,
    subject: Option<MemberId>,
    bits: &[Permissions],
) -> Result<Vec<MemberId>, ServiceError> {
    let c = ctx.community()?;
    let mut out: Vec<MemberId> = subject.into_iter().collect();
    for b in bits {
        for m in resolve_audience(ctx.tx, c, &Audience::Permission(*b), ctx.now_ms)? {
            if !out.contains(&m) {
                out.push(m);
            }
        }
    }
    Ok(out)
}
