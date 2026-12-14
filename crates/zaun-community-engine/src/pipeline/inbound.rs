//! A connection opening, closing or sending text, up to the envelope handed to the step.

use zaun_community_protocol::envelope::{ErrorBody, ResponseEnvelope, VersionRange, parse_command};
use zaun_community_protocol::framing::{Inbound as Frame, Pushed, classify};

use crate::Engine;
use crate::conn::{Answered, ConnState};
use crate::repo::{attachments, connections};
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
    /// answers). A bound connection is sent `HELLO_REQUIRED` without a `request_id`, so its
    /// client says `session.hello` again at once.
    pub(crate) fn on_opened(&mut self, tref: &TransportRef, now: u64, out: &mut Effects) {
        if tref.0.starts_with(crate::bot_policy::BOT_REF_PREFIX) {
            self.open_bot(tref, now, out);
            return;
        }
        let open_creation = self.host.creation != crate::CreationPolicy::Closed;
        if let Some(conn) = self.conns.get_mut(tref) {
            conn.flow.start_session(now);
            // What was sent before the transport restarted may not have reached the client.
            conn.answered.clear();
            let bound = conn.binding.is_some() && !conn.closing;
            self.conns.reset_reassembler(tref, open_creation);
            // A bound client that stayed connected does not know the host restarted, and an
            // idle one would wait for its next keep-alive to learn it (§6.3): tell it now.
            if bound {
                let nudge = ResponseEnvelope::error(None, ErrorBody::hello_required());
                self.respond(tref, &nudge, out);
            }
            return;
        }
        // New connections are paced host-wide before anything is stored for them (§12).
        if !self.guard.limiter.open(now) || self.conns.unbound_count() >= UNBOUND_CAP {
            out.control.push(Control::Close(tref.clone()));
            return;
        }
        let deadline = now.saturating_add(self.config.unbound_deadline_ms);
        match connections::insert_unbound(self.db.conn(), &tref.0, now, deadline) {
            Ok(id) => {
                let mut state = ConnState::new(id, tref.clone(), self.host.window);
                state.reassembler = crate::conn::unbound_reassembler(open_creation);
                state.deadline = Some(deadline);
                self.conns.insert(state);
            }
            Err(e) => self.note(format!("open connection: {e}")),
        }
    }

    /// The transport removed the connection: its state and row go; the member stays.
    pub(crate) fn on_closed(&mut self, tref: &TransportRef, now: u64, out: &mut Effects) {
        let Some(mut state) = self.conns.remove(tref) else {
            return;
        };
        self.persist_ack_of(&mut state, now);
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
            // Uploads no file was offered for yet end with the member's last connection:
            // nothing can offer them now, and they would hold its upload slots (§12).
            if !self.conns.has_member(c, m)
                && let Err(e) = attachments::abandon_waiting(self.db.conn(), c, m, now)
            {
                self.note(format!("close connection: uploads: {e}"));
            }
        }
    }

    /// One inbound text: classify, reassemble, then process a complete envelope.
    ///
    /// Every text but a whole envelope costs one `commands` token here, before any work on
    /// it: non-protocol text and unknown prefixes (§5.3), and each fragment before it is
    /// stored (§5.2), so reassembly is bounded by the rate limit too. A refused text is
    /// dropped silently. A whole envelope is charged once parsed (`on_envelope`), and an
    /// envelope reassembled from charged fragments is not charged again.
    pub(crate) fn on_text(&mut self, tref: &TransportRef, text: &str, now: u64, out: &mut Effects) {
        if self.conns.get(tref).is_none() {
            self.on_opened(tref, now, out);
        }
        let frame = classify(text);
        let charged = !matches!(frame, Frame::Whole(_));
        if charged && self.charge_commands(tref, "", now).is_err() {
            return;
        }
        let Some(conn) = self.conns.get_mut(tref) else {
            return;
        };
        let json = match frame {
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
            Frame::Fragment(f) => match self.conns.push_fragment(tref, f, now) {
                Some(Pushed::Complete(json)) => json,
                _ => return,
            },
        };
        self.on_envelope(tref, &json, charged, now, out);
    }

    /// One complete envelope; `charged` when its fragments already paid for it.
    fn on_envelope(
        &mut self,
        tref: &TransportRef,
        json: &str,
        charged: bool,
        now: u64,
        out: &mut Effects,
    ) {
        let Some(conn) = self.conns.get(tref) else {
            return;
        };
        let env = match parse_command(json, conn.version) {
            Ok(env) => env,
            Err(rejection) => {
                // §5.3: malformed text costs a token before it is answered.
                if charged || self.charge_commands(tref, "", now).is_ok() {
                    self.respond(tref, &rejection.into_response(), out);
                }
                return;
            }
        };
        let Some(conn) = self.conns.get_mut(tref) else {
            return;
        };
        if env.is_signal() {
            self.on_signal(tref, &env, now, out);
            self.hint_resume(tref, &env.kind, now, out);
            return;
        }
        let Some(request_id) = env.request_id else {
            return;
        };
        if conn.binding.is_some() {
            conn.flow.commanded(now);
            if env.kind != "sync.ack" {
                conn.flow.asked(now);
            }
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
        let charge = if charged {
            Ok(())
        } else {
            self.charge_commands(tref, &env.kind, now)
        };
        if let Err(e) = charge {
            let binding = self.conns.get(tref).and_then(|c| c.binding);
            self.note_bot_refusal(binding, &env.kind, &e, now);
            self.respond(tref, &ResponseEnvelope::error(Some(request_id), e), out);
            return;
        }
        if !negotiated && env.kind != "session.hello" {
            let r = ResponseEnvelope::error(Some(request_id), ErrorBody::hello_required());
            self.respond(tref, &r, out);
            return;
        }
        if env.kind == "sync.ack" && self.fast_ack(tref, &env, now, out) {
            return self.release_typing(tref, out);
        }
        let reply = self.execute(tref, &env, request_id, now);
        let welcomed = env.kind == "session.hello" && reply.changes.hello.is_some();
        // Acks are never resent with the same id (§10.5); they would only crowd the list.
        let answered =
            (!reply.transient && !reply.silent && env.kind != "sync.ack").then_some(Answered {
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
        self.hint_resume(tref, &env.kind, now, out);
        let binding = self.conns.get(tref).and_then(|s| s.binding);
        // A post ends its author's typing in its channel, at once (§10.5).
        if let (Some((c, m)), Some(ch), "message.send") =
            (binding, env.channel_id, env.kind.as_str())
        {
            self.guard.signals.stopped(c, ch, m);
            self.flush_typing(now, out);
        }
        self.release_typing(tref, out);
        self.voice_after(&env.kind, binding.map(|b| b.0), now);
    }
}
