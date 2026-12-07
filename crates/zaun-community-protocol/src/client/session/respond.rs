//! Responses: correlation, transient retries, the welcome, and binding responses (§6, §7).

use serde_json::value::RawValue;

use super::{Session, SessionState};
use crate::client::pending::{Origin, Pending};
use crate::client::retry::is_transient;
use crate::client::{ClientEvent, ProtocolError, Response, decode_response};
use crate::command::object::{Binding, Cursors};
use crate::command::{community, invite, migration};
use crate::envelope::{ErrorBody, Outcome, ResponseEnvelope};
use crate::error_code::ErrorCode;
use crate::ids::RequestId;

/// Sends of one request answered `INTERNAL` before that answer is taken as final (§7.3).
pub const INTERNAL_TRIES: u32 = 5;

impl Session {
    pub(super) fn on_response(
        &mut self,
        response: ResponseEnvelope,
        now_ms: u64,
        out: &mut Vec<ClientEvent>,
    ) {
        let Some(id) = response.request_id else {
            if let Outcome::Err(e) = &response.outcome
                && e.code == ErrorCode::HelloRequired
            {
                return self.host_restarted(now_ms);
            }
            if let Outcome::Err(e) = response.outcome {
                out.push(ClientEvent::ProtocolError(
                    ProtocolError::UncorrelatedError(e),
                ));
            }
            return;
        };
        if let Some(index) = self.ack_ids.iter().position(|(a, _)| *a == id) {
            if let Outcome::Err(e) = response.outcome {
                self.ack_refused(index, e, now_ms, out);
            }
            return;
        }
        let result = match response.outcome {
            Outcome::Ok(body) => Ok(body),
            Outcome::Err(e) => Err(e),
        };
        if let Err(e) = &result
            && self.keep_pending(&id, e, now_ms, out)
        {
            return;
        }
        // §6.3: an answer to a command sent behind the hello counts only once the welcome
        // verified; one before it (a host out of order) is dropped and the command resent.
        if self.state != SessionState::Ready && self.pending.is_early(&id) {
            return;
        }
        // An unknown id is a duplicate of an answered request (§7.3 retries): drop it, except
        // a later welcome, whose challenge may be the one the host now expects.
        let Some(pending) = self.pending.remove(&id) else {
            if let Ok(body) = result {
                self.on_repeat_welcome(id, body, now_ms);
            }
            return;
        };
        match pending.origin {
            Origin::Hello(nonce) => return self.on_welcome(id, result, nonce, now_ms, out),
            Origin::Resume => self.resumes_in_flight = self.resumes_in_flight.saturating_sub(1),
            Origin::User => {}
        }
        match &result {
            Ok(body) => self.on_success(&pending, body, out),
            Err(e) => self.on_failure(e, out),
        }
        out.push(ClientEvent::Response(Response {
            request_id: id,
            kind: pending.kind,
            result,
        }));
    }

    /// Transient errors reschedule the same request (§7.3); `HELLO_REQUIRED` keeps it for
    /// the resend after a new hello. Returns whether the request stays pending.
    fn keep_pending(
        &mut self,
        id: &RequestId,
        error: &ErrorBody,
        now_ms: u64,
        out: &mut Vec<ClientEvent>,
    ) -> bool {
        let retry = self.config.retry;
        let Some(p) = self.pending.get_mut(id) else {
            return false;
        };
        let is_hello = matches!(p.origin, Origin::Hello(_));
        // An INTERNAL failure that repeats is no passing trouble: the answer is final.
        let gave_up = error.code == ErrorCode::Internal && p.attempt >= INTERNAL_TRIES;
        if is_transient(error) && !gave_up {
            p.next_ms = retry.next_at(now_ms, p.attempt, Some(error));
            p.refused = true;
            out.push(ClientEvent::Retrying {
                request_id: *id,
                kind: p.kind,
                error: error.clone(),
                retry_at_ms: p.next_ms,
            });
            return true;
        }
        // SPEC: `HELLO_REQUIRED` means the host lost the session (for example a restart).
        // The command did not reach the dispatcher, so it is kept and resent after a new
        // hello instead of being reported as final.
        if error.code == ErrorCode::HelloRequired && !is_hello {
            if self.state == SessionState::Ready
                && let Err(e) = self.hello(now_ms)
            {
                out.push(ClientEvent::ProtocolError(ProtocolError::AutoSend(e)));
            }
            return true;
        }
        false
    }

    /// Learns the binding and initial cursors from binding responses (only when the
    /// response names the community that was requested), and applies sync pages.
    fn on_success(&mut self, pending: &Pending, body: &RawValue, out: &mut Vec<ClientEvent>) {
        let (community_id, member_id, cursors) = match pending.kind {
            "community.create" => match decode_response::<community::Create>(body) {
                Ok(c) => (Some(c.community_id), c.member_id, c.cursors),
                Err(_) => return,
            },
            // The requested community is the envelope's or, failing that, the one the
            // welcome proved; the response must name it (§8.6, §8.9).
            "invite.redeem" | "membership.request" => {
                match decode_response::<invite::Redeem>(body) {
                    Ok(a) => (Some(a.community_id), a.member_id, a.cursors),
                    Err(_) => return,
                }
            }
            // A member that moved with its community keeps its own cursors: the new host's
            // copy of the streams continues the old one's, and `sync.resume` asks from there.
            "migration.reauth" => match decode_response::<migration::Reauth>(body) {
                Ok(a) => (Some(a.community_id), a.member_id, Cursors::default()),
                Err(_) => return,
            },
            "sync.resume" => return self.on_resumed(pending, body, out),
            "sync.events" => return self.on_events_page(pending, body, out),
            _ => return,
        };
        let requested = pending.community.or(self.config.community_id);
        match (requested, community_id) {
            (Some(r), Some(c)) if r != c => {}
            (Some(community_id), _) => {
                self.binding = Some(Binding {
                    community_id,
                    member_id,
                });
                self.cursors.seed(&cursors);
                return;
            }
            (None, _) => {}
        }
        out.push(ClientEvent::ProtocolError(ProtocolError::BindingMismatch));
    }
}
