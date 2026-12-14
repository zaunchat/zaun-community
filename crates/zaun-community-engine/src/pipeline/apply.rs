//! After the transaction: framing, connection changes, the response and live events.

use zaun_community_protocol::envelope::{ErrorBody, ResponseEnvelope};
use zaun_community_protocol::event::{Event, MemberRemoved, RemovalReason};
use zaun_community_protocol::framing::{FragId, encode};

use crate::pipeline::outcome::Reply;

/// Most removed members' connections kept at once for their client's next hello.
pub(crate) const REMOVED_KEEP_MAX: usize = 100;
use crate::Engine;
use crate::transport::{Control, Effects, TransportRef};

/// Frames an envelope JSON text into transport messages (§5.1). A frame that cannot be
/// encoded (larger than `max_frame`) is replaced by `INTERNAL`.
pub(crate) fn frame(json: &str, budget: usize) -> Vec<String> {
    let id = FragId::random().unwrap_or(FragId::from_bytes([0x5a; 8]));
    match encode(json, budget, id) {
        Ok(frame) => frame.into_messages(),
        Err(_) => {
            let fallback =
                serde_json::to_string(&ResponseEnvelope::error(None, ErrorBody::internal()))
                    .unwrap_or_default();
            encode(&fallback, budget, id)
                .map(|f| f.into_messages())
                .unwrap_or_default()
        }
    }
}

impl Engine {
    /// Closes a removed member's connection. A client away now gets the removal before its
    /// next welcome and drops it, so the connection waits for that hello to say it again
    /// (`removal_after_hello`), unless [`REMOVED_KEEP_MAX`] already wait: kept connections
    /// count against `max_connections`, and a ban wave must not hold them for a week.
    pub(crate) fn keep_removed(&mut self, tref: &TransportRef, reason: RemovalReason, now: u64) {
        let kept = self.conns.iter().filter(|c| c.removed.is_some()).count();
        let Some(conn) = self.conns.get_mut(tref) else {
            return;
        };
        conn.closing = true;
        if kept < REMOVED_KEEP_MAX {
            conn.removed = Some(reason);
            conn.deadline = Some(now.saturating_add(crate::service::REMOVED_KEEP_MS));
            return;
        }
        let (id, at) = (
            conn.conn_id,
            now.saturating_add(crate::service::END_GRACE_MS),
        );
        conn.deadline = Some(at);
        if let Err(e) = crate::repo::connections::close_at(self.db.conn(), id, at) {
            self.note(format!("removed connection: {e}"));
        }
    }

    /// Drops the stale connection `id` a `migration.reauth` replaced (its row is gone with
    /// the new binding) and closes it, so nothing more goes to it.
    fn drop_replaced(&mut self, id: i64, now: u64, out: &mut Effects) {
        let Some(tref) = self
            .conns
            .iter()
            .find(|c| c.conn_id == id)
            .map(|c| c.tref.clone())
        else {
            return;
        };
        if let Some(mut state) = self.conns.remove(&tref) {
            self.persist_ack_of(&mut state, now);
        }
        out.control.push(Control::Close(tref));
    }

    /// After the welcome on a removed member's connection: `member.removed` again, now that
    /// the client applies events (the one sent at the removal reached a client that was away
    /// before this welcome, and was dropped), then the grace period before the connection
    /// goes (specification §6.1).
    pub(super) fn removal_after_hello(&mut self, tref: &TransportRef, now: u64, out: &mut Effects) {
        let Some(conn) = self.conns.get_mut(tref) else {
            return;
        };
        let (Some(reason), Some((c, _)), true) = (conn.removed, conn.binding, conn.closing) else {
            return;
        };
        let (id, at) = (
            conn.conn_id,
            now.saturating_add(crate::service::END_GRACE_MS),
        );
        conn.deadline = Some(at);
        if let Err(e) = crate::repo::connections::close_at(self.db.conn(), id, at) {
            self.note(format!("removed connection: {e}"));
        }
        let removed = Event::MemberRemoved(MemberRemoved { reason });
        match crate::service::event_envelope(&removed, c, None, "live", now, None) {
            Ok(json) => self.send_json(tref, &json, out),
            Err(e) => self.note(format!("member.removed: {e:?}")),
        }
    }

    /// Applies connection changes, sends the response, then queues live events. When this
    /// host stopped operating a community, flushes the outbox and then closes every
    /// connection bound to it after the grace period.
    pub(crate) fn finish(
        &mut self,
        tref: &TransportRef,
        mut reply: Reply,
        now: u64,
        out: &mut Effects,
    ) {
        let removed = std::mem::take(&mut reply.changes.removed);
        let send_file = reply.changes.send_file.take();
        let send_images = std::mem::take(&mut reply.changes.send_images);
        let end_community = reply.changes.end_community.take();
        let controls = std::mem::take(&mut reply.changes.controls);
        // §10.5: a successful `sync.ack` is not answered; the answer would tell the client
        // nothing and cost it a message and a window slot.
        let ack = reply.changes.ack.take();
        let quiet = ack.is_some() || reply.silent;
        let hold = reply.changes.hold.take().zip(reply.held.take());
        for (c, ch, seq, before) in std::mem::take(&mut reply.changes.edit_before) {
            self.pushes.befores.note(c, ch, seq, before);
        }
        if let Some(old) = reply.changes.replaced.take() {
            self.drop_replaced(old, now, out);
        }
        if let Some(binding) = reply.changes.bind {
            self.conns.bind(tref, binding);
        }
        if let Some(conn) = self.conns.get_mut(tref) {
            let ch = reply.changes;
            if let Some((version, challenge)) = ch.hello {
                conn.version = Some(version);
                // A retried hello keeps its challenge's issue time (it expires as issued).
                let issued = conn
                    .challenge
                    .filter(|(c, _)| *c == challenge)
                    .map_or(now, |(_, at)| at);
                conn.challenge = Some((challenge, issued));
                // A hosted bot's local connection never goes away unnoticed: no owed cap.
                let local = conn.tref.0.starts_with(crate::bot_policy::BOT_REF_PREFIX);
                conn.flow.set_prompt(ch.prompt_acks && !local);
                // Nor is anything relayed to it: nothing to save by holding its pushes.
                conn.flow.set_hold(ch.push_hold && !local);
                conn.flow.digest.counts = ch.activity_counts;
                conn.flow.start_session(now);
                conn.held_pair = ch.held_pair;
            } else if ch.held_pair.is_some() {
                conn.held_pair = ch.held_pair;
            }
            if ch.consume_challenge {
                conn.challenge = None;
            }
            if ch.bind.is_some() {
                conn.deadline = None;
                conn.flow.start_session(now);
            }
            if ch.end_binding {
                conn.closing = true;
                conn.deadline = Some(now.saturating_add(crate::service::END_GRACE_MS));
            }
            if ch.resynced {
                conn.flow.resync(now);
            }
        }
        if let Some((member, channels)) = &ack {
            self.apply_ack(tref, *member, channels, now);
        }
        if !quiet {
            self.send_json(tref, &reply.json, out);
        }
        if let Some((hold, env)) = hold {
            self.start_review(*hold, env, now, out);
        }
        if let Some((file, relay)) = send_file {
            out.control.push(Control::SendFile {
                to: tref.clone(),
                file,
                caption: zaun_community_protocol::command::attachment::caption(file.attachment),
                relay,
            });
        }
        if let Some((c, _)) = self.conns.get(tref).and_then(|s| s.binding) {
            for sha3 in send_images {
                out.control.push(Control::SendImage {
                    to: tref.clone(),
                    community: c,
                    caption: zaun_community_protocol::expression::image_caption(&sha3),
                    sha3,
                });
            }
        }
        out.control.extend(controls);
        for live in reply.live {
            self.push_live(&live, now);
        }
        for (c, m, reason, texts) in removed {
            let Some(other) = self.conns.of_member(c, m).map(|s| s.tref.clone()) else {
                continue;
            };
            for json in &texts {
                self.send_json(&other, json, out);
            }
            self.keep_removed(&other, reason, now);
        }
        if let Some(c) = end_community {
            // The journaled `community.descriptor_updated` goes out first, the publisher
            // included; a closing connection is no longer pushed to (§4.3, §6.1).
            self.distribute(now, out);
            let deadline = now.saturating_add(crate::service::END_GRACE_MS);
            for conn in self.conns.iter_mut() {
                if !conn.closing && conn.binding.is_some_and(|(bc, _)| bc == c) {
                    conn.closing = true;
                    conn.deadline = Some(deadline);
                }
            }
        }
    }
}
