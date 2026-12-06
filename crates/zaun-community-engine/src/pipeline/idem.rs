//! Idempotency records of bound connections (§7.3) and gate errors (§6.1, §6.4).

use rusqlite::Connection;
use zaun_community_protocol::envelope::{BodyHash, ErrorBody, Reason, Replay, replay};
use zaun_community_protocol::ids::{CommunityId, MemberId};
use zaun_community_protocol::limits::IDEMPOTENCY_RETENTION_MS;
use zaun_community_protocol::permissions::GateDenial;

use crate::pipeline::step::{Input, Step, TxErr};
use crate::repo::idempotency::{self, Record};
use crate::service::Actor;

/// A bound connection's idempotency key prefix: `(community, member)`.
type Key = (CommunityId, MemberId);

/// The error of a membership-state gate denial.
pub(super) fn gate_error(d: GateDenial, actor: &Actor) -> ErrorBody {
    match d {
        GateDenial::NotBound => ErrorBody::not_bound(),
        GateDenial::AlreadyBound => ErrorBody::conflict(Reason::AlreadyBound),
        GateDenial::PendingApproval => ErrorBody::pending_approval(),
        GateDenial::Suspended => ErrorBody::suspended(actor.member.suspended_until),
        GateDenial::Banned => ErrorBody::banned(),
    }
}

/// Looks up the bound idempotency record: `Some(Replay)` to resend, `Err` on reuse.
pub(super) fn lookup(tx: &Connection, inp: &Input<'_>, key: Key) -> Result<Option<Step>, TxErr> {
    let Some(rec) = idempotency::get(tx, key.0, key.1, inp.request_id, inp.now)? else {
        return Ok(None);
    };
    match replay(
        &rec.command,
        &BodyHash::from_bytes(rec.body_hash),
        &inp.env.kind,
        &inp.env.body_hash(),
    ) {
        Replay::Resend => {
            let json = crate::service::restore_response(
                tx,
                inp.host,
                key.0,
                inp.request_id,
                &rec.command,
                rec.response,
            )?;
            Ok(Some(Step::Replay(json)))
        }
        Replay::Conflict => Err(TxErr::Early(ErrorBody::conflict(Reason::RequestIdReused))),
    }
}

/// Stores the idempotency record of a bound key (§7.3, ≥ 24 h).
pub(crate) fn record(tx: &Connection, inp: &Input<'_>, key: Key, json: &str) -> Result<(), TxErr> {
    let rec = Record {
        command: inp.env.kind.clone(),
        body_hash: *inp.env.body_hash().as_bytes(),
        // An invitation's link is not kept: its secret is rebuilt on a replay.
        response: crate::service::redact_response(&inp.env.kind, json),
    };
    idempotency::put(
        tx,
        key.0,
        key.1,
        inp.request_id,
        &rec,
        inp.now,
        inp.now.saturating_add(IDEMPOTENCY_RETENTION_MS),
    )?;
    Ok(())
}
