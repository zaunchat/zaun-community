//! One command inside its transaction: session gating, body parsing, idempotency lookup,
//! dispatch and the idempotency record (specification §6.1, §7.3; `schema.md` "Transaction
//! boundaries").

use rusqlite::Connection;
use zaun_community_protocol::command::Command;
use zaun_community_protocol::envelope::{CommandEnvelope, ErrorBody, ResponseEnvelope};
use zaun_community_protocol::ids::RequestId;
use zaun_community_protocol::permissions::{Access, gate, gate_unbound, required};

use crate::pipeline::idem::{gate_error, lookup, record};
use crate::pipeline::limits;
use crate::service::ratelimit::limiter::Limiter;
use crate::service::review::ReviewPass;
use crate::service::{
    Actor, Ctx, EnvelopeInfo, HostInfo, LiveEvent, ServiceError, SessionChanges, SessionInfo,
    body_error, dispatch,
};

/// The result of a committed step.
#[derive(Debug)]
pub(crate) enum Step {
    /// Send this stored response again; nothing ran (§7.3).
    Replay(String),
    /// The handler held the command for review (§8.13 "Review"): nothing is answered now.
    Held(Box<SessionChanges>),
    /// The handler succeeded.
    Done {
        /// The response envelope JSON.
        json: String,
        /// Connection changes to apply.
        changes: Box<SessionChanges>,
        /// Live events to push.
        live: Vec<LiveEvent>,
    },
}

/// Why the transaction rolled back.
#[derive(Debug)]
pub(crate) enum TxErr {
    /// Refused before the handler ran: never recorded.
    Early(ErrorBody),
    /// The handler refused: recorded when its code is recorded and the command mutating.
    Handler(ErrorBody),
    /// Unexpected failure: `INTERNAL`.
    Internal(String),
}

impl From<rusqlite::Error> for TxErr {
    fn from(e: rusqlite::Error) -> Self {
        Self::Internal(e.to_string())
    }
}

impl From<serde_json::Error> for TxErr {
    fn from(e: serde_json::Error) -> Self {
        Self::Internal(e.to_string())
    }
}

impl From<ServiceError> for TxErr {
    fn from(e: ServiceError) -> Self {
        match e {
            ServiceError::Reply(b) => Self::Handler(b),
            ServiceError::Internal(s) => Self::Internal(s),
        }
    }
}

/// The inputs of one step.
pub(crate) struct Input<'a> {
    pub host: &'a HostInfo,
    pub env: &'a CommandEnvelope,
    pub info: &'a EnvelopeInfo,
    pub session: &'a SessionInfo,
    pub request_id: RequestId,
    pub mutating: bool,
    pub now: u64,
    /// Members of the envelope's community online now (a message's fan-out, §12).
    pub live: u32,
}

/// Runs idempotency → gating → parse → rate limits → handler → pending cap and quota
/// counts → record, all in `tx`. `review` is the run of a held command after its review: it
/// was looked up and charged when it was held, so neither happens again, and it publishes.
pub(crate) fn run(
    tx: &Connection,
    inp: &Input<'_>,
    limiter: &mut Limiter,
    review: Option<ReviewPass>,
) -> Result<Step, TxErr> {
    let reviewed = review.is_some();
    let kind = inp.env.kind.as_str();
    // A binding whose member row is gone (an expired pending request, §8.9) is not bound.
    let actor = match inp.session.binding {
        Some((c, m)) => Some(
            Actor::load(tx, c, m, inp.now)?.ok_or_else(|| TxErr::Early(ErrorBody::not_bound()))?,
        ),
        None => None,
    };
    match (inp.session.binding, &actor) {
        (Some(key), Some(a)) => {
            let hello_without_id = kind == "session.hello" && inp.env.community_id.is_none();
            if !hello_without_id && inp.env.community_id != Some(key.0) {
                return Err(TxErr::Early(ErrorBody::wrong_community()));
            }
            // §7.3: a retry of a command that already ran gets its stored response, whatever
            // happened since: a suspension, a hand-off, and (`schema.md`) the binding that
            // `community.create` / `invite.redeem` made, before the unbound-only `CONFLICT` of
            // §6.1. A banned member hears `BANNED` instead (§6.4).
            if inp.mutating
                && !reviewed
                && a.state() != zaun_community_protocol::model::MembershipState::Banned
                && let Some(step) = lookup(tx, inp, key)?
            {
                return Ok(step);
            }
            // After a hand-off or suspension (`community.descriptor.publish` naming another host,
            // or no delegation), or once the delegation expired (§4.3 rule 4), this host no
            // longer operates the community. The owner may still hello and publish a
            // descriptor that re-delegates here.
            let recovery = matches!(kind, "session.hello" | "community.descriptor.publish");
            if !recovery
                && !crate::repo::communities::state_owner(tx, key.0)?
                    .is_some_and(|r| r.operating(inp.now))
            {
                return Err(TxErr::Early(ErrorBody::host_not_authorized()));
            }
            gate(a.state(), kind).map_err(|d| TxErr::Early(gate_error(d, a)))?;
            // An owner-only row admits nobody else, whatever its bits (permissions §6),
            // checked here once for every such command; handlers keep their own check. The
            // host operator's bot commands do not come through here.
            if required(kind).is_some_and(|r| r.access == Access::Owner) && !a.is_owner {
                return Err(TxErr::Early(ErrorBody::forbidden(None, None)));
            }
        }
        _ => gate_unbound(kind).map_err(|_| TxErr::Early(ErrorBody::not_bound()))?,
    }
    let command = Command::parse(kind, inp.env.body.get())
        .and_then(|c| c.validate_at(inp.now).map(|()| c))
        .map_err(|e| TxErr::Early(body_error(&e)))?;
    let admitted = if reviewed {
        limits::Admitted::none()
    } else {
        limits::before(tx, limiter, inp, &command, actor.as_ref())?
    };
    let mut ctx = Ctx::new(tx, inp.now, inp.host, inp.info, inp.session, actor);
    ctx.review = review;
    let body = match dispatch(&command, &mut ctx) {
        Ok(body) => body,
        Err(e) => {
            if let ServiceError::Reply(b) = &e {
                limits::failed(limiter, inp, &command, b);
            }
            return Err(e.into());
        }
    };
    if let Some(refusal) = ctx.changes.refusal.take() {
        // A refusal whose writes stay (AutoMod's `BLOCKED`, §8.17): answered and recorded
        // here, in the transaction that keeps them; nothing was created, so no quota counts.
        let (changes, live) = ctx.into_live();
        let json = serde_json::to_string(&ResponseEnvelope::error(Some(inp.request_id), refusal))?;
        if inp.mutating
            && let Some((c, m)) = inp.session.binding.or(changes.bind)
        {
            record(tx, inp, (c, m), &json)?;
        }
        return Ok(Step::Done {
            json,
            changes: Box::new(changes),
            live,
        });
    }
    if ctx.changes.hold.is_some() {
        return Ok(Step::Held(Box::new(ctx.into_live().0)));
    }
    limits::after(tx, limiter, inp, &command, &body, &admitted)?;
    let (changes, live) = ctx.into_live();
    let json = serde_json::to_string(&ResponseEnvelope::ok_json(inp.request_id, &body)?)?;
    if inp.mutating
        && let Some((c, m)) = inp.session.binding.or(changes.bind)
    {
        record(tx, inp, (c, m), &json)?;
    }
    Ok(Step::Done {
        json,
        changes: Box::new(changes),
        live,
    })
}
