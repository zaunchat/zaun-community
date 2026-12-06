//! `member.status.set` and `presence.list` (specification §8.3, §10.5), and the expiry of
//! custom statuses.

use rusqlite::Connection;
use zaun_community_protocol::bits::Permissions;
use zaun_community_protocol::command::presence::{Presences, StatusSet};
use zaun_community_protocol::event::Event;
use zaun_community_protocol::ids::{CommunityId, MemberId};

use crate::repo::{members, members::status as member_status};
use crate::service::members::view::{self, Viewer};
use crate::service::{Audience, Ctx, Handled, LiveEvent, ServiceError, event_envelope, ok};

/// `member.status.set`: replaces (or clears) the actor's own custom status; everyone else
/// gets `member.updated` (live).
///
/// # Errors
/// `FORBIDDEN`, `NOT_BOUND`, `INTERNAL`.
pub fn set(ctx: &mut Ctx<'_>, body: &StatusSet) -> Handled {
    let actor = ctx.actor()?.clone();
    ctx.require(None, false, Permissions::empty())?;
    let (c, m) = (actor.community, actor.id());
    let status = member_status::Status {
        text: body.text.clone(),
        emoji: body.emoji.clone(),
        expires_at: body.expires_at.filter(|_| !body.clears()),
    };
    member_status::set(ctx.tx, c, m, &status, ctx.now_ms)?;
    let rec = members::get(ctx.tx, c, m)?
        .ok_or_else(|| ServiceError::Internal("member vanished".into()))?;
    let public = view::object(ctx.tx, c, &rec, Viewer::PUBLIC)?;
    ctx.emit_live(
        Audience::Admitted { except: Some(m) },
        &Event::MemberUpdated(public),
    )?;
    let viewer = Viewer::of(ctx)?;
    ok(&view::object(ctx.tx, c, &rec, viewer)?)
}

/// `presence.list`: who is online, idle or dnd, and doing what.
///
/// # Errors
/// `FORBIDDEN`, `NOT_BOUND`.
pub fn list(ctx: &mut Ctx<'_>) -> Handled {
    let c = ctx.actor()?.community;
    ctx.require(None, false, Permissions::empty())?;
    let presences = ctx.host.presences.borrow().list(c);
    ok(&Presences { presences })
}

/// Clears the custom statuses whose time is up; one `member.updated` per member to the rest
/// of its community.
///
/// # Errors
/// SQLite and serialisation failures.
pub(crate) fn status_timers(tx: &Connection, now: u64) -> Result<Vec<LiveEvent>, ServiceError> {
    let mut out = Vec::new();
    for (c, m) in member_status::take_expired(tx, now)? {
        let Some(rec) = members::get(tx, c, m)? else {
            continue;
        };
        let public = view::object(tx, c, &rec, Viewer::PUBLIC)?;
        let json = event_envelope(&Event::MemberUpdated(public), c, None, "live", now, None)
            .map_err(|e| ServiceError::Internal(e.to_string()))?;
        out.push(LiveEvent {
            community: c,
            audience: Audience::Admitted { except: Some(m) },
            json,
        });
    }
    Ok(out)
}

/// The custom-status fields of a member object.
///
/// # Errors
/// SQLite errors.
pub(crate) fn fields(
    conn: &Connection,
    c: CommunityId,
    m: MemberId,
) -> rusqlite::Result<(Option<String>, Option<String>, Option<u64>)> {
    Ok(member_status::get(conn, c, m)?
        .map(|s| (s.text, s.emoji, s.expires_at))
        .unwrap_or_default())
}
