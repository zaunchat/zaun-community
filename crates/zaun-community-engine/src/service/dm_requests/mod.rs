//! Direct-message requests between members (specification §8.15.1, ADR-0025).
//!
//! The host keeps a request (who asked whom, the note, the request key and the requester's
//! signature) until the recipient answers it, the requester cancels it or it expires. It
//! checks both members' signatures against their registered member keys, and relays the
//! sealed link of an accepted request to the requester in its own event stream, which the host
//! cannot open. A declined
//! request is kept (and reads as pending to the requester) until it expires, so it can't be
//! asked again at once; a block refuses all of a member's requests. Bots take no part.

use rusqlite::Connection;
use zaun_community_protocol::command::Command;
use zaun_community_protocol::command::dm::DmRequestsFrom;
use zaun_community_protocol::command::dm_request::{
    Accept, BlockRemove, Blocks, Cancel, Decline, DmRequest, Requests, Send,
};
use zaun_community_protocol::command::object::Opaque;
use zaun_community_protocol::crypto::dm_link::DmRoute;
use zaun_community_protocol::event::{DmRequestAccepted, DmRequestClosed, DmRequestEnd};
use zaun_community_protocol::ids::DmRequestId;
use zaun_community_protocol::keys::PublicKey;
use zaun_community_protocol::limits::{DM_BLOCKS_MAX, DM_REQUEST_TTL_MS, DM_REQUESTS_PENDING_MAX};

use crate::prelude::*;
use crate::repo::dm_requests::{self as repo, RequestRow};
use crate::repo::{dms, members};
use crate::service::lockdown::emit::to_members;

/// The minimum signature suite: suite 1 is the only one (§3.3).
const MIN_SUITE: u8 = 1;
/// Expired requests closed per tick pass.
const SWEEP_BATCH: u32 = 200;

/// Runs a `dm.request.*` or `dm.block.*` command.
///
/// # Errors
/// The handler's error.
pub fn route(ctx: &mut Ctx<'_>, command: &Command) -> Handled {
    match command {
        Command::DmRequestSend(b) => send(ctx, b),
        Command::DmRequestAccept(b) => accept(ctx, b),
        Command::DmRequestDecline(b) => decline(ctx, b),
        Command::DmRequestCancel(b) => cancel(ctx, b),
        Command::DmRequestList(_) => list(ctx),
        Command::DmBlockList(_) => block_list(ctx),
        Command::DmBlockRemove(b) => block_remove(ctx, b),
        _ => not_yet(),
    }
}

fn closed() -> ServiceError {
    ErrorBody::forbidden(None, Some(Reason::DmsClosed)).into()
}

/// The actor, refused when it is a bot (bots use `dm.open`).
fn person(ctx: &Ctx<'_>) -> Result<Actor, ServiceError> {
    let actor = ctx.actor()?.clone();
    if dms::bot_grants(ctx.tx, actor.community, actor.id())?.is_some() {
        return Err(ErrorBody::forbidden(None, None).into());
    }
    Ok(actor)
}

/// A member's registered member key.
fn member_key(tx: &Connection, c: CommunityId, m: MemberId) -> Result<PublicKey, ServiceError> {
    let bytes = members::key(tx, c, m)?
        .filter(|k| !k.is_empty())
        .ok_or_else(ErrorBody::not_found)?;
    PublicKey::from_bytes(&bytes)
        .map_err(|_| ServiceError::Internal("a stored member key does not parse".into()))
}

/// The request object as its two members see it.
fn view(tx: &Connection, c: CommunityId, row: &RequestRow) -> Result<DmRequest, ServiceError> {
    let from_key = members::key(tx, c, row.from)?.unwrap_or_default();
    Ok(DmRequest {
        request_id: row.request_id,
        from: row.from,
        to: row.to,
        note: row.note.clone(),
        kem_pk: Opaque(row.kem_pk.clone()),
        sig: Opaque(row.sig.clone()),
        from_key: Opaque(from_key),
        created_at: row.created_at,
        expires_at: row.expires_at,
    })
}

/// A request of the actor's community that is still alive at `now`.
fn live(ctx: &Ctx<'_>, c: CommunityId, id: DmRequestId) -> Result<RequestRow, ServiceError> {
    repo::get(ctx.tx, c, id)?
        .filter(|r| r.expires_at > ctx.now_ms)
        .ok_or_else(|| ErrorBody::not_found().into())
}

/// `dm.request.send`.
///
/// # Errors
/// `FORBIDDEN` (a bot), `BAD_REQUEST{member_id}` (the actor, or a bot), `NOT_FOUND` (no such
/// admitted member), `FORBIDDEN{reason:"dms_closed"}` (requests off, blocked, or declined
/// and not yet expired), `CONFLICT{reason:"duplicate"}` (a request between the two is
/// pending), `CONFLICT{reason:"limit_reached"}` (too many pending), `INVALID_SIGNATURE`.
fn send(ctx: &mut Ctx<'_>, body: &Send) -> Handled {
    let actor = person(ctx)?;
    let (c, me, to) = (actor.community, actor.id(), body.member_id);
    if to == me {
        return Err(ErrorBody::bad_request(Some("member_id")).into());
    }
    members::get(ctx.tx, c, to)?
        .filter(|m| m.state.is_admitted())
        .ok_or_else(ErrorBody::not_found)?;
    if dms::bot_grants(ctx.tx, c, to)?.is_some() {
        return Err(ErrorBody::bad_request(Some("member_id")).into());
    }
    if repo::setting(ctx.tx, c, to)? == DmRequestsFrom::Nobody || repo::blocked(ctx.tx, c, to, me)?
    {
        return Err(closed());
    }
    let now = ctx.now_ms;
    for (from, other) in [(me, to), (to, me)] {
        if let Some(r) = repo::between(ctx.tx, c, from, other)? {
            if r.expires_at <= now {
                // Expired but not swept yet: it goes now.
                expire(ctx.tx, c, &r, now)?;
            } else if r.declined && from == me {
                return Err(closed());
            } else if !r.declined {
                return Err(ErrorBody::conflict(Reason::Duplicate).into());
            }
        }
    }
    if repo::of(ctx.tx, c, me, true, now)?.len() >= DM_REQUESTS_PENDING_MAX {
        return Err(ErrorBody::conflict(Reason::LimitReached).into());
    }
    let route = DmRoute {
        community: c,
        from: me,
        to,
    };
    let key = member_key(ctx.tx, c, me)?;
    route
        .verify_request(&key, body.kem_pk.as_bytes(), body.sig.as_bytes(), MIN_SUITE)
        .map_err(|_| ErrorBody::invalid_signature("sig"))?;
    let row = RequestRow {
        request_id: ctx.new_id(DmRequestId::random)?,
        from: me,
        to,
        note: body.note.clone(),
        kem_pk: body.kem_pk.as_bytes().to_vec(),
        sig: body.sig.as_bytes().to_vec(),
        created_at: now,
        expires_at: now.saturating_add(DM_REQUEST_TTL_MS),
        declined: false,
    };
    repo::insert(ctx.tx, c, &row)?;
    let v = view(ctx.tx, c, &row)?;
    ctx.emit_member(
        &Audience::Members(vec![me, to]),
        &Event::DmRequestCreated(Box::new(v.clone())),
    )?;
    ok(&v)
}

/// `dm.request.accept`.
///
/// # Errors
/// `NOT_FOUND` (no such live request to the actor, or declined), `INVALID_SIGNATURE`.
fn accept(ctx: &mut Ctx<'_>, body: &Accept) -> Handled {
    let actor = person(ctx)?;
    let (c, me) = (actor.community, actor.id());
    let r = live(ctx, c, body.request_id)?;
    if r.to != me || r.declined {
        return Err(ErrorBody::not_found().into());
    }
    let route = DmRoute {
        community: c,
        from: r.from,
        to: me,
    };
    let key = member_key(ctx.tx, c, me)?;
    route
        .verify_link(&key, &r.kem_pk, body.sealed_link.as_bytes(), MIN_SUITE)
        .map_err(|_| ErrorBody::invalid_signature("sealed_link"))?;
    repo::delete(ctx.tx, c, r.request_id)?;
    let to_key = members::key(ctx.tx, c, me)?.unwrap_or_default();
    let full = DmRequestAccepted {
        request_id: r.request_id,
        from: r.from,
        to: me,
        sealed_link: Some(body.sealed_link.clone()),
        to_key: Some(Opaque(to_key)),
    };
    ctx.emit_member(
        &Audience::Members(vec![r.from]),
        &Event::DmRequestAccepted(Box::new(full)),
    )?;
    let own = DmRequestAccepted {
        request_id: r.request_id,
        from: r.from,
        to: me,
        sealed_link: None,
        to_key: None,
    };
    ctx.emit_member(
        &Audience::Members(vec![me]),
        &Event::DmRequestAccepted(Box::new(own)),
    )?;
    ok(&Empty {})
}

/// `dm.request.decline`: the requester is not told.
///
/// # Errors
/// `NOT_FOUND` (no such live request to the actor), `CONFLICT{reason:"limit_reached"}` (the
/// block list is full).
fn decline(ctx: &mut Ctx<'_>, body: &Decline) -> Handled {
    let actor = person(ctx)?;
    let (c, me) = (actor.community, actor.id());
    let r = live(ctx, c, body.request_id)?;
    if r.to != me {
        return Err(ErrorBody::not_found().into());
    }
    if body.block && !repo::blocked(ctx.tx, c, me, r.from)? {
        if repo::block_count(ctx.tx, c, me)? >= DM_BLOCKS_MAX {
            return Err(ErrorBody::conflict(Reason::LimitReached).into());
        }
        repo::block(ctx.tx, c, me, r.from, ctx.now_ms)?;
    }
    if !r.declined {
        repo::decline(ctx.tx, c, r.request_id)?;
        let event = Event::DmRequestClosed(DmRequestClosed {
            request_id: r.request_id,
            reason: DmRequestEnd::Declined,
        });
        ctx.emit_member(&Audience::Members(vec![me]), &event)?;
    }
    ok(&Empty {})
}

/// `dm.request.cancel`.
///
/// # Errors
/// `NOT_FOUND` (no such live request by the actor).
fn cancel(ctx: &mut Ctx<'_>, body: &Cancel) -> Handled {
    let actor = person(ctx)?;
    let (c, me) = (actor.community, actor.id());
    let r = live(ctx, c, body.request_id)?;
    if r.from != me {
        return Err(ErrorBody::not_found().into());
    }
    repo::delete(ctx.tx, c, r.request_id)?;
    let event = Event::DmRequestClosed(DmRequestClosed {
        request_id: r.request_id,
        reason: DmRequestEnd::Cancelled,
    });
    // A recipient who declined it already saw it go.
    let to = if r.declined { vec![me] } else { vec![me, r.to] };
    ctx.emit_member(&Audience::Members(to), &event)?;
    ok(&Empty {})
}

/// `dm.request.list`.
fn list(ctx: &mut Ctx<'_>) -> Handled {
    let actor = person(ctx)?;
    let (c, me, now) = (actor.community, actor.id(), ctx.now_ms);
    let mut out = Requests {
        incoming: Vec::new(),
        outgoing: Vec::new(),
    };
    for r in repo::of(ctx.tx, c, me, false, now)? {
        out.incoming.push(view(ctx.tx, c, &r)?);
    }
    for r in repo::of(ctx.tx, c, me, true, now)? {
        out.outgoing.push(view(ctx.tx, c, &r)?);
    }
    ok(&out)
}

/// `dm.block.list`.
fn block_list(ctx: &mut Ctx<'_>) -> Handled {
    let actor = person(ctx)?;
    ok(&Blocks {
        member_ids: repo::blocks(ctx.tx, actor.community, actor.id())?,
    })
}

/// `dm.block.remove` (idempotent).
fn block_remove(ctx: &mut Ctx<'_>, body: &BlockRemove) -> Handled {
    let actor = person(ctx)?;
    repo::unblock(ctx.tx, actor.community, actor.id(), body.member_id)?;
    ok(&Empty {})
}

/// Deletes an expired request and tells both (the requester of a declined one too, which
/// reads as an expiry).
fn expire(tx: &Connection, c: CommunityId, r: &RequestRow, now: u64) -> Result<(), ServiceError> {
    repo::delete(tx, c, r.request_id)?;
    let event = Event::DmRequestClosed(DmRequestClosed {
        request_id: r.request_id,
        reason: DmRequestEnd::Expired,
    });
    let to = if r.declined {
        vec![r.from]
    } else {
        vec![r.from, r.to]
    };
    to_members(tx, c, now, None, &event, &to)
}

/// The tick's sweep: closes requests that expired by `now`. Returns how many.
///
/// # Errors
/// SQLite or serialisation errors.
pub(crate) fn sweep(tx: &Connection, now: u64) -> Result<usize, ServiceError> {
    let due = repo::due(tx, now, SWEEP_BATCH)?;
    for (c, r) in &due {
        expire(tx, *c, r, now)?;
    }
    Ok(due.len())
}

/// `m` left or was removed: its pending requests go, and the other member of each is told.
///
/// # Errors
/// SQLite or serialisation errors.
pub(crate) fn member_gone(
    tx: &Connection,
    c: CommunityId,
    m: MemberId,
    now: u64,
) -> Result<(), ServiceError> {
    for r in repo::involving(tx, c, m)? {
        repo::delete(tx, c, r.request_id)?;
        let other = if r.from == m { r.to } else { r.from };
        // A recipient who declined it has already seen it go.
        if r.declined && other == r.to {
            continue;
        }
        let event = Event::DmRequestClosed(DmRequestClosed {
            request_id: r.request_id,
            reason: DmRequestEnd::Gone,
        });
        to_members(tx, c, now, None, &event, &[other])?;
    }
    Ok(())
}
