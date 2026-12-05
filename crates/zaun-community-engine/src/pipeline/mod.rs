//! The command pipeline for one connection: framing (§5) → envelope (§7) → the transaction
//! of `step.rs` → connection changes → the framed response.

mod apply;
mod guard;
mod idem;
mod limits;
mod reply;
mod send;
mod signal_push;
mod signals;
mod step;
mod voice;

pub(crate) use apply::frame;
pub(crate) use guard::sig_state::SIGNAL_MS;
pub(crate) use guard::{Guard, rl_quota};

use zaun_community_protocol::envelope::{ErrorBody, ResponseEnvelope, VersionRange, parse_command};
use zaun_community_protocol::framing::{Inbound as Frame, Pushed, classify};

use crate::Engine;
use crate::conn::{Answered, ConnState};
use crate::repo::connections;
use crate::transport::{Control, Effects, Outbound, TransportRef};

/// Most unbound connections at once (`schema.md`, `limits.unbound_connections`).
const UNBOUND_CAP: usize = 1_000;
/// The one plain-language notice for non-protocol text on an unbound connection (§5.3).
const NOTICE: &str = "This is a Zaun community host. Open this link in a Zaun client.";

impl Engine {
    /// A new connection: an unbound `connections` row with a deadline (§6.1).
    ///
    /// A known reference is re-announced (the SimpleX adapter re-announces every existing
    /// contact after a restart): its row and binding are kept; only the in-memory transport
    /// state is reset (reassembler, an empty in-flight window, not stalled, no recent
    /// answers). The client is expected to send `session.hello` again.
    pub(crate) fn on_opened(&mut self, tref: &TransportRef, now: u64, out: &mut Effects) {
        if tref.0.starts_with(crate::bot_policy::BOT_REF_PREFIX) {
            self.open_bot(tref, now, out);
            return;
        }
        if let Some(conn) = self.conns.get_mut(tref) {
            conn.reassembler = zaun_community_protocol::framing::Reassembler::new();
            conn.flow.start_session(now);
            // What was sent before the transport restarted may not have reached the client.
            conn.answered.clear();
            return;
        }
        if self.conns.unbound_count() >= UNBOUND_CAP {
            out.control.push(Control::Close(tref.clone()));
            return;
        }
        let deadline = now.saturating_add(self.config.unbound_deadline_ms);
        match connections::insert_unbound(self.db.conn(), &tref.0, now, deadline) {
            Ok(id) => {
                let mut state = ConnState::new(id, tref.clone(), self.host.window);
                state.deadline = Some(deadline);
                self.conns.insert(state);
            }
            Err(e) => self.note(format!("open connection: {e}")),
        }
    }

    /// The transport removed the connection: its state and row go; the member stays.
    pub(crate) fn on_closed(&mut self, tref: &TransportRef, now: u64, out: &mut Effects) {
        let Some(state) = self.conns.remove(tref) else {
            return;
        };
        if let Err(e) = connections::delete(self.db.conn(), state.conn_id) {
            self.note(format!("close connection: {e}"));
        }
        if let Some((c, m)) = state.binding {
            self.guard.signals.forget(c, m);
            // Others see the member go offline (§10.5), after a window in which a
            // reconnection would undo it.
            self.host.presences.borrow_mut().remove(c, m, now);
            self.flush_presence(now, out);
            // A voice stay ends with its connection.
            self.voice_reconcile(c, now);
        }
    }

    /// One inbound text: classify, reassemble, then process a complete envelope.
    pub(crate) fn on_text(&mut self, tref: &TransportRef, text: &str, now: u64, out: &mut Effects) {
        if self.conns.get(tref).is_none() {
            self.on_opened(tref, now, out);
        }
        let Some(conn) = self.conns.get_mut(tref) else {
            return;
        };
        let json = match classify(text) {
            Frame::NotProtocol => {
                if conn.binding.is_none() && !conn.notice_sent {
                    conn.notice_sent = true;
                    out.send.push(Outbound {
                        to: tref.clone(),
                        text: NOTICE.to_owned(),
                    });
                }
                return;
            }
            Frame::UnknownPrefix => {
                let r = ResponseEnvelope::error(
                    None,
                    ErrorBody::unsupported_version(VersionRange::CURRENT),
                );
                self.respond(tref, &r, out);
                return;
            }
            Frame::MalformedFragment => return,
            Frame::Whole(json) => json.to_owned(),
            Frame::Fragment(f) => match conn.reassembler.push(f, now) {
                Pushed::Complete(json) => json,
                Pushed::Pending | Pushed::Duplicate | Pushed::Discarded(_) => return,
            },
        };
        self.on_envelope(tref, &json, now, out);
    }

    /// One complete envelope.
    fn on_envelope(&mut self, tref: &TransportRef, json: &str, now: u64, out: &mut Effects) {
        let Some(conn) = self.conns.get_mut(tref) else {
            return;
        };
        let env = match parse_command(json, conn.version) {
            Ok(env) => env,
            Err(rejection) => {
                self.respond(tref, &rejection.into_response(), out);
                return;
            }
        };
        if env.is_signal() {
            self.on_signal(tref, &env, now, out);
            return;
        }
        let Some(request_id) = env.request_id else {
            return;
        };
        if conn.binding.is_some() {
            conn.flow.last_active_ms = now;
        }
        // §7.3: a resend whose answer is still on its way is neither answered nor charged
        // again; the answer it would get queues behind the first one anyway.
        let body_hash = *env.body_hash().as_bytes();
        if conn.answer_on_its_way(request_id, &body_hash, now) {
            return;
        }
        if env.kind == "session.hello" {
            // A new session: the client may have dropped what it was sent before.
            conn.answered.clear();
        }
        let negotiated = conn.version.is_some();
        if let Err(e) = self.charge_commands(tref, &env.kind, now) {
            self.respond(tref, &ResponseEnvelope::error(Some(request_id), e), out);
            return;
        }
        if !negotiated && env.kind != "session.hello" {
            let r = ResponseEnvelope::error(Some(request_id), ErrorBody::hello_required());
            self.respond(tref, &r, out);
            return;
        }
        let reply = self.execute(tref, &env, request_id, now);
        let welcomed = env.kind == "session.hello" && reply.changes.hello.is_some();
        // Acks are never resent with the same id (§10.5); they would only crowd the list.
        let answered = (!reply.transient && env.kind != "sync.ack").then_some(Answered {
            request_id,
            body_hash,
            at: now,
        });
        self.finish(tref, reply, now, out);
        if welcomed {
            self.removal_after_hello(tref, now, out);
            self.presence_after_hello(tref, now);
        }
        if let Some(answered) = answered
            && let Some(conn) = self.conns.get_mut(tref)
        {
            conn.note_answered(answered);
        }
        let community = self.conns.get(tref).and_then(|s| s.binding).map(|b| b.0);
        self.voice_after(&env.kind, community, now);
    }
}
