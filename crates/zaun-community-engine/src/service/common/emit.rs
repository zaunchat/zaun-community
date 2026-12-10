//! Event emission and audit inside the command's transaction (ADR-0007, `schema.md`
//! "Transaction boundaries" steps 5–6).

use serde_json::Value;
use zaun_community_protocol::ids::AuditId;

use crate::prelude::*;
use crate::repo::audit::AuditRecord;
use crate::repo::messages::events as message_events;
use crate::repo::{audit, counters, events};
use crate::service::common::event_json::{envelope, related_channel};
use crate::service::{Audience, LiveEvent, resolve_audience};

impl Ctx<'_> {
    /// The community events are emitted in: the actor's, or the one just bound.
    fn event_community(&self) -> Result<CommunityId, ServiceError> {
        self.actor
            .as_ref()
            .map(|a| a.community)
            .or(self.changes.bind.map(|(c, _)| c))
            .or(self.operator)
            .ok_or_else(|| ErrorBody::not_bound().into())
    }

    /// The event's `actor_id`: the bound member, or the one just bound.
    fn event_actor(&self) -> Option<MemberId> {
        self.actor
            .as_ref()
            .map(Actor::id)
            .or(self.changes.bind.map(|(_, m)| m))
    }

    /// Appends `event` to channel `ch`'s stream: assigns the next `channel_seq`, inserts the
    /// `events` and `outbox` rows. Returns the sequence.
    ///
    /// # Errors
    /// SQLite or serialisation errors (`INTERNAL`).
    pub fn emit_channel(&mut self, ch: ChannelId, event: &Event) -> Result<u64, ServiceError> {
        let actor = self.event_actor();
        self.emit_channel_by(ch, event, actor)
    }

    /// [`Ctx::emit_channel`] with the envelope's `actor_id` given: `None` for what the host
    /// itself posts (an AutoMod alert, §8.17).
    ///
    /// # Errors
    /// SQLite or serialisation errors (`INTERNAL`).
    pub fn emit_channel_by(
        &mut self,
        ch: ChannelId,
        event: &Event,
        actor: Option<MemberId>,
    ) -> Result<u64, ServiceError> {
        let c = self.event_community()?;
        let subject = match event {
            Event::MessageCreated(b) => Some(b.message_id),
            Event::MessageUpdated(b) => Some(b.message_id),
            Event::MessageDeleted(b) => Some(b.message_id),
            _ => None,
        };
        // An edit's earlier events take the edited state, so the old text is not replayed
        // (deletions redact in `messages::tombstone`).
        if let (Event::MessageUpdated(_), Some(m)) = (event, subject) {
            message_events::redact(self.tx, c, m)?;
        }
        let seq = counters::next_channel(self.tx, c, ch)?;
        let json = envelope(event, c, Some(ch), "channel", self.now_ms, actor)?;
        events::insert_about(
            self.tx,
            c,
            Some((ch, seq)),
            event.name(),
            &json,
            self.now_ms,
            subject,
        )?;
        Ok(seq)
    }

    /// Appends `event` to the member stream of every member in `audience` (resolved now):
    /// one `events` row, one `member_stream` row per recipient with its next `member_seq`,
    /// one `outbox` row.
    ///
    /// # Errors
    /// SQLite or serialisation errors (`INTERNAL`).
    pub fn emit_member(&mut self, audience: &Audience, event: &Event) -> Result<(), ServiceError> {
        let c = self.event_community()?;
        // Whole membership states (a role, channel or profile change reaches everyone) are
        // journaled set-wise: two statements instead of two per member.
        if let Some((states, except)) = audience.whole_states() {
            if !events::any_in(self.tx, c, states, except)? {
                return Ok(());
            }
            let ch = related_channel(event);
            let json = envelope(event, c, ch, "member", self.now_ms, self.event_actor())?;
            let id = events::insert(self.tx, c, None, event.name(), &json, self.now_ms)?;
            events::journal_states(self.tx, c, states, except, id)?;
            return Ok(());
        }
        let recipients = resolve_audience(self.tx, c, audience, self.now_ms)?;
        if recipients.is_empty() {
            return Ok(());
        }
        let ch = related_channel(event);
        let json = envelope(event, c, ch, "member", self.now_ms, self.event_actor())?;
        let id = events::insert(self.tx, c, None, event.name(), &json, self.now_ms)?;
        for m in recipients {
            let seq = counters::next_member(self.tx, c, m)?;
            events::journal(self.tx, c, m, seq, id)?;
        }
        Ok(())
    }

    /// Queues a live event, pushed after commit to the active members of `audience`; never
    /// stored (§9.1).
    ///
    /// # Errors
    /// Serialisation errors (`INTERNAL`).
    pub fn emit_live(&mut self, audience: Audience, event: &Event) -> Result<(), ServiceError> {
        let ch = related_channel(event);
        self.emit_live_at(audience, ch, event)
    }

    /// [`Ctx::emit_live`] with the envelope's `channel_id` given (interaction events to the
    /// invoker carry the interaction's channel, §9.2).
    ///
    /// # Errors
    /// Serialisation errors (`INTERNAL`).
    pub fn emit_live_at(
        &mut self,
        audience: Audience,
        ch: Option<ChannelId>,
        event: &Event,
    ) -> Result<(), ServiceError> {
        let community = self.event_community()?;
        let json = envelope(
            event,
            community,
            ch,
            "live",
            self.now_ms,
            self.event_actor(),
        )?;
        self.live.push(LiveEvent {
            community,
            audience,
            json,
        });
        Ok(())
    }

    /// Writes an audit entry by the actor (§8.8). `target` is `(kind, id bytes)`; `changes`
    /// is `{"field": [old, new]}` and never holds message content or secrets. The host
    /// operator's bot changes have no actor (§8.13, `actor_id: null`).
    ///
    /// # Errors
    /// SQLite errors (`INTERNAL`), `NOT_BOUND`.
    pub fn audit(
        &mut self,
        action: &'static str,
        target: (&'static str, Option<Vec<u8>>),
        channel: Option<ChannelId>,
        reason: Option<String>,
        changes: &Value,
    ) -> Result<AuditId, ServiceError> {
        let c = self.event_community()?;
        let actor = match (self.event_actor(), self.operator) {
            (Some(a), _) => Some(a),
            // The operator's `zaun-host bot …` changes are the host's own.
            (None, Some(_)) if action.starts_with("bot.") => None,
            // Anything else the operator does acts for the owner: `audit_log` requires an
            // actor for those actions, so the entry names the owner.
            (None, Some(oc)) => Some(
                crate::repo::communities::owner(self.tx, oc)?
                    .ok_or_else(|| ServiceError::from(ErrorBody::not_bound()))?,
            ),
            (None, None) => return Err(ErrorBody::not_bound().into()),
        };
        let audit_id = self.new_id(AuditId::random)?;
        let rec = AuditRecord {
            audit_id,
            actor,
            action,
            target_kind: target.0,
            target_id: target.1,
            channel_id: channel,
            reason,
            changes: changes.to_string(),
        };
        audit::insert(self.tx, c, &rec, self.now_ms)?;
        Ok(audit_id)
    }
}
