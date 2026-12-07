//! Running a step, recording failures, applying connection changes and answering.

use zaun_community_protocol::envelope::{
    CommandEnvelope, ErrorBody, ResponseEnvelope, is_mutating,
};
use zaun_community_protocol::ids::RequestId;

use crate::Engine;
use crate::conn::{IssuedHello, UnboundRecord};
use crate::pipeline::step::{self, Input, Step, TxErr};
use crate::service::{EnvelopeInfo, LiveEvent, SessionChanges, SessionInfo};
use crate::transport::TransportRef;

/// The response JSON of one command plus what to apply after commit.
pub(super) struct Reply {
    pub(super) json: String,
    pub(super) changes: SessionChanges,
    pub(super) live: Vec<LiveEvent>,
    /// A transient error (§7.3: not recorded), which the client may retry with the same
    /// `request_id`.
    pub(super) transient: bool,
}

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
                    return Reply {
                        json: rec.response.clone(),
                        changes: SessionChanges::default(),
                        live: Vec::new(),
                        transient: false,
                    };
                }
                return error_reply(
                    request_id,
                    ErrorBody::conflict(zaun_community_protocol::envelope::Reason::RequestIdReused),
                );
            }
        }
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
            session: &session,
            request_id,
            mutating,
            now,
        };
        let limiter = &mut self.guard.limiter;
        let result = self.db.transaction(|tx| step::run(tx, &input, limiter));
        let failure = match result {
            Ok(Step::Replay(json)) => {
                return Reply {
                    json,
                    changes: SessionChanges::default(),
                    live: Vec::new(),
                    transient: false,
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
                    json,
                    changes: *changes,
                    live,
                    transient: false,
                };
            }
            Err(TxErr::Early(e)) => return error_reply(request_id, e),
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
        reply
    }
}

pub(super) fn error_reply(request_id: RequestId, e: ErrorBody) -> Reply {
    let transient = !e.is_recorded();
    let json =
        serde_json::to_string(&ResponseEnvelope::error(Some(request_id), e)).unwrap_or_default();
    Reply {
        json,
        changes: SessionChanges::default(),
        live: Vec::new(),
        transient,
    }
}
