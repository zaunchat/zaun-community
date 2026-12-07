//! Ephemeral signals (specification §10.5): no response, no idempotency, never stored.
//! A signal passes the same gate, parse, validation and permission checks as a command
//! (errors are dropped silently), at most one per member per channel per 3 s. It is pushed
//! as a live event only to active members (typing: those viewing and able to view the
//! channel), outside the in-flight window, and dropped for a recipient with queued events.

use serde_json::Value;
use zaun_community_protocol::command::Command;
use zaun_community_protocol::envelope::CommandEnvelope;
use zaun_community_protocol::ids::ChannelId;
use zaun_community_protocol::model::TypingMode;
use zaun_community_protocol::permissions::gate;

use crate::Engine;
use crate::conn::Viewing;
use crate::service::ratelimit::plan::{Sender, commands};
use crate::service::{Actor, Ctx, EnvelopeInfo, SessionInfo, dispatch};
use crate::transport::{Effects, TransportRef};

impl Engine {
    /// One signal envelope from `tref`.
    pub(super) fn on_signal(
        &mut self,
        tref: &TransportRef,
        env: &CommandEnvelope,
        now: u64,
        out: &mut Effects,
    ) {
        let Some(conn) = self.conns.get_mut(tref) else {
            return;
        };
        let Some((c, m)) = conn
            .binding
            .filter(|_| conn.version.is_some() && !conn.closing)
        else {
            return;
        };
        conn.flow.last_active_ms = now;
        let sender = Sender {
            conn: conn.conn_id,
            member: Some((c, m)),
        };
        let charge = commands(sender, &env.kind);
        if env.community_id != Some(c) || self.guard.limiter.charge(&charge, now).is_err() {
            return;
        }
        let Ok(cmd) = Command::parse(&env.kind, env.body.get())
            .and_then(|cmd| cmd.validate_at(now).map(|()| cmd))
        else {
            return;
        };
        match &cmd {
            Command::SignalTyping(b) => {
                let ch = match (env.channel_id, b.channel_id) {
                    (Some(a), Some(b)) if a != b => return,
                    (a, b) => a.or(b),
                };
                let Some(ch) = ch.filter(|ch| self.guard.signals.allow(c, m, Some(*ch), now))
                else {
                    return;
                };
                // `off`: the channel takes no typing signals at all (§10.5).
                let off = crate::repo::channels::get(self.db.conn(), c, ch)
                    .ok()
                    .flatten()
                    .is_none_or(|r| r.typing == TypingMode::Off);
                if off {
                    return;
                }
                if self.authorize(sender, env, &cmd, Some(ch), now).is_some() {
                    self.guard.signals.typed(c, ch, m);
                    self.flush_typing(now, out);
                }
            }
            Command::SignalPresence(b) => {
                let Some(outcome) = self.authorize(sender, env, &cmd, None, now) else {
                    return;
                };
                if let Some(v) = outcome.get("viewing") {
                    let ch = serde_json::from_value::<ChannelId>(v.clone()).ok();
                    let viewing = ch.map_or(Viewing::None, Viewing::Channel);
                    if let Some(conn) = self.conns.get_mut(tref) {
                        conn.flow.digest.set_viewing(viewing, now);
                        let due = conn.flow.digest.due(crate::conn::DIGEST_MIN_MS);
                        self.digest_may_be_due(due);
                    }
                }
                if let Some(status) = b.status
                    && self.guard.signals.allow(c, m, None, now)
                {
                    let live = self
                        .conns
                        .get(tref)
                        .is_some_and(|s| crate::pipeline::signal_push::presence_live(s, now));
                    self.host.presences.borrow_mut().set(
                        c,
                        m,
                        status,
                        b.activity.clone(),
                        live,
                        now,
                    );
                    self.flush_presence(now, out);
                }
            }
            _ => {}
        }
    }

    /// The gate and the handler's checks; `None` when the signal is refused.
    fn authorize(
        &self,
        sender: Sender,
        env: &CommandEnvelope,
        cmd: &Command,
        channel: Option<ChannelId>,
        now: u64,
    ) -> Option<Value> {
        let (c, m) = sender.member?;
        let db = self.db.conn();
        let actor = Actor::load(db, c, m, now).ok()??;
        gate(actor.state(), &env.kind).ok()?;
        let info = EnvelopeInfo {
            kind: env.kind.clone(),
            request_id: None,
            community_id: Some(c),
            channel_id: channel,
        };
        let session = SessionInfo {
            conn_id: sender.conn,
            challenge: None,
            retried_hello: None,
            binding: Some((c, m)),
            held_pair: None,
            local: false,
        };
        let mut ctx = Ctx::new(db, now, &self.host, &info, &session, Some(actor));
        dispatch(cmd, &mut ctx).ok()
    }
}
