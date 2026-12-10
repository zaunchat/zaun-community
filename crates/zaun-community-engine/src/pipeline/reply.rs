//! Running a step, recording failures, applying connection changes and answering.

use zaun_community_protocol::envelope::{CommandEnvelope, ErrorBody, is_mutating};
use zaun_community_protocol::ids::RequestId;

use crate::Engine;
use crate::conn::{IssuedHello, UnboundRecord};
use crate::pipeline::outcome::{Reply, error_reply};
use crate::pipeline::step::{self, Input, Step, TxErr};
use crate::service::review::ReviewPass;
use crate::service::{EnvelopeInfo, SessionInfo};
use crate::transport::TransportRef;

impl Engine {
    /// Runs one command's transaction and records failures (§7.3).
    pub(super) fn execute(
        &mut self,
        tref: &TransportRef,
        env: &CommandEnvelope,
        request_id: RequestId,
        now: u64,
    ) -> Reply {
        let mutating = is_mutating(&env.kind);
        let Some(conn) = self.conns.get(tref) else {
            return error_reply(request_id, ErrorBody::internal());
        };
        let hello_hash = (env.kind == "session.hello").then(|| *env.body_hash().as_bytes());
        let session = SessionInfo {
            conn_id: conn.conn_id,
            challenge: conn.valid_challenge(now),
            retried_hello: hello_hash.and_then(|h| conn.retried_hello(request_id, &h, now)),
            // A removed member's client saying hello again gets an unbound welcome, then
            // hears why (`removal_after_hello`).
            binding: conn
                .binding
                .filter(|_| hello_hash.is_none() || conn.removed.is_none()),
            held_pair: conn.held_pair,
            local: tref.0.starts_with(crate::bot_policy::BOT_REF_PREFIX),
        };
        if session.binding.is_none() && mutating {
            let hash = *env.body_hash().as_bytes();
            if let Some(rec) = conn
                .unbound_records
                .iter()
                .find(|r| r.request_id == request_id)
            {
                if rec.command == env.kind && rec.body_hash == hash {
                    return Reply::answer(rec.response.clone());
                }
                return error_reply(
                    request_id,
                    ErrorBody::conflict(zaun_community_protocol::envelope::Reason::RequestIdReused),
                );
            }
        }
        if mutating
            && let Some((c, m)) = session.binding
            && let Some(reply) = self.held_resend(c, m, request_id, env)
        {
            return reply;
        }
        self.run_step(tref, env, request_id, &session, None, now)
    }

    /// Runs `env`'s transaction on the connection `session` describes, and records a failure
    /// (§7.3). `review` is the run of a held command after its review bots allowed it.
    pub(crate) fn run_step(
        &mut self,
        tref: &TransportRef,
        env: &CommandEnvelope,
        request_id: RequestId,
        session: &SessionInfo,
        review: Option<ReviewPass>,
        now: u64,
    ) -> Reply {
        let mutating = is_mutating(&env.kind);
        let hello_hash = (env.kind == "session.hello").then(|| *env.body_hash().as_bytes());
        let info = EnvelopeInfo {
            kind: env.kind.clone(),
            request_id: Some(request_id),
            community_id: env.community_id,
            channel_id: env.channel_id,
        };
        let input = Input {
            host: &self.host,
            env,
            info: &info,
            session,
            request_id,
            mutating,
            now,
            live: env.community_id.map_or(0, |c| self.conns.online(c)),
        };
        let limiter = &mut self.guard.limiter;
        let result = self
            .db
            .transaction(|tx| step::run(tx, &input, limiter, review));
        let failure = match result {
            Ok(Step::Replay(json)) => return Reply::answer(json),
            Ok(Step::Held(changes)) => {
                return Reply {
                    changes: *changes,
                    held: Some(env.clone()),
                    ..Reply::silent()
                };
            }
            Ok(Step::Done {
                json,
                changes,
                live,
            }) => {
                if let (Some(body_hash), Some((_, challenge))) = (hello_hash, changes.hello)
                    && let Some(conn) = self.conns.get_mut(tref)
                {
                    conn.hello = Some(IssuedHello {
                        request_id,
                        body_hash,
                        challenge,
                        proof: changes.hello_proof.clone(),
                    });
                }
                return Reply {
                    changes: *changes,
                    live,
                    ..Reply::answer(json)
                };
            }
            Err(TxErr::Early(e)) => {
                self.note_bot_refusal(session.binding, &env.kind, &e, now);
                return error_reply(request_id, e);
            }
            Err(TxErr::Internal(note)) => {
                self.note(format!("{}: {note}", env.kind));
                return error_reply(request_id, ErrorBody::internal());
            }
            Err(TxErr::Handler(e)) => e,
        };
        let reply = error_reply(request_id, failure.clone());
        if mutating && failure.is_recorded() {
            match session.binding {
                Some(key) => {
                    let saved = self.db.transaction(|tx| {
                        crate::pipeline::idem::record(tx, &input, key, &reply.json)
                    });
                    if let Err(TxErr::Internal(e)) = saved {
                        self.note(format!("record failure: {e}"));
                    }
                }
                None => {
                    if let Some(conn) = self.conns.get_mut(tref) {
                        conn.remember(UnboundRecord {
                            request_id,
                            command: env.kind.clone(),
                            body_hash: *env.body_hash().as_bytes(),
                            response: reply.json.clone(),
                        });
                    }
                }
            }
        }
        self.note_bot_refusal(session.binding, &env.kind, &failure, now);
        reply
    }
}
