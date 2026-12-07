//! A held command decided: published by running it again, or refused with `BLOCKED`; either
//! way its sender's original `request_id` is answered, and a resend gets the same answer.

use serde_json::json;
use zaun_community_protocol::envelope::ErrorBody;
use zaun_community_protocol::ids::{AuditId, MemberId};
use zaun_community_protocol::limits::IDEMPOTENCY_RETENTION_MS;

use crate::Engine;
use crate::conn::Answered;
use crate::pipeline::{Reply, error_reply};
use crate::repo::audit::{self, AuditRecord};
use crate::repo::idempotency::{self, Record};
use crate::service::review::ReviewPass;
use crate::service::review::state::Held;
use crate::service::{ServiceError, SessionInfo};
use crate::transport::{Effects, TransportRef};

impl Engine {
    /// Every review bot allowed or flagged `id`: run it again (no hold, no second charge)
    /// to publish it under the id the bots saw and file its flags, and answer it.
    pub(crate) fn publish_reviewed(&mut self, id: u64, now: u64, out: &mut Effects) {
        let Some(mut held) = self.host.reviews.borrow_mut().remove(id) else {
            return;
        };
        let (tref, session) = self.member_session(&held);
        let pass = ReviewPass {
            message_id: held.hold.message_id,
            flags: std::mem::take(&mut held.flags),
        };
        let reply = self.run_step(&tref, &held.env, held.request_id, &session, Some(pass), now);
        self.answer_held(&tref, &held, reply, now, out);
    }

    /// Refuses `id` with `BLOCKED{reason}`: nothing of it was stored or announced. The
    /// refusal is recorded for resends; a bot's block (`by`, the bot's member) is audited as
    /// `message.block`, without the content.
    pub(crate) fn refuse_reviewed(
        &mut self,
        id: u64,
        by: Option<MemberId>,
        reason: &str,
        now: u64,
        out: &mut Effects,
    ) {
        let Some(held) = self.host.reviews.borrow_mut().remove(id) else {
            return;
        };
        let reply = error_reply(held.request_id, ErrorBody::blocked(reason));
        let saved = self.db.transaction(|tx| -> Result<(), ServiceError> {
            let (c, m) = (held.hold.community, held.hold.member);
            if let Some(bot) = by {
                let kind = if held.env.kind == "message.edit" {
                    "edit"
                } else {
                    "post"
                };
                let rec = AuditRecord {
                    audit_id: AuditId::random()?,
                    actor: Some(bot),
                    action: "message.block",
                    target_kind: "member",
                    target_id: Some(m.as_bytes().to_vec()),
                    channel_id: held.env.channel_id,
                    reason: Some(reason.chars().take(512).collect()),
                    changes: json!({ "kind": [null, kind] }).to_string(),
                };
                audit::insert(tx, c, &rec, now)?;
            }
            let rec = Record {
                command: held.env.kind.clone(),
                body_hash: *held.env.body_hash().as_bytes(),
                response: reply.json.clone(),
            };
            let until = now.saturating_add(IDEMPOTENCY_RETENTION_MS);
            idempotency::put(tx, c, m, held.request_id, &rec, now, until)?;
            Ok(())
        });
        if let Err(e) = saved {
            self.note(format!("review block: {e:?}"));
        }
        let (tref, _) = self.member_session(&held);
        self.answer_held(&tref, &held, reply, now, out);
    }

    /// The author's live connection (if any) and the session its command runs in now.
    fn member_session(&mut self, held: &Held) -> (TransportRef, SessionInfo) {
        let (c, m) = (held.hold.community, held.hold.member);
        let conn = self.conns.of_member(c, m);
        let session = SessionInfo {
            conn_id: conn.as_ref().map_or(0, |s| s.conn_id),
            challenge: None,
            retried_hello: None,
            binding: Some((c, m)),
            held_pair: conn.as_ref().and_then(|s| s.held_pair),
            local: false,
        };
        let tref = conn.map_or_else(|| TransportRef(String::new()), |s| s.tref.clone());
        (tref, session)
    }

    /// Sends a decided command's answer on the author's connection, if it has one; its
    /// events and controls go out either way. Without one, the client's resend gets the
    /// recorded answer.
    fn answer_held(
        &mut self,
        tref: &TransportRef,
        held: &Held,
        reply: Reply,
        now: u64,
        out: &mut Effects,
    ) {
        if self.conns.get(tref).is_none() {
            out.control.extend(reply.changes.controls);
            for live in &reply.live {
                self.push_live(live, now);
            }
            return;
        }
        let transient = reply.transient;
        self.finish(tref, reply, now, out);
        if let Some(conn) = self.conns.get_mut(tref)
            && !transient
        {
            conn.note_answered(Answered {
                request_id: held.request_id,
                body_hash: *held.env.body_hash().as_bytes(),
                at: now,
            });
        }
    }
}
