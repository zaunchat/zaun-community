//! `sync.ack` without a transaction (specification §10.5): a bound, live connection's ack
//! only moves its in-memory flow control, and the acknowledged member cursor is written to
//! `delivery_state` at most every [`PERSIST_ACK_MS`](crate::conn::PERSIST_ACK_MS) and when
//! the connection closes.

use zaun_community_protocol::command::Command;
use zaun_community_protocol::command::object::Empty;
use zaun_community_protocol::envelope::CommandEnvelope;
use zaun_community_protocol::event::Event;
use zaun_community_protocol::ids::{ChannelId, CommunityId, MemberId};

use crate::Engine;
use crate::repo::delivery;
use crate::transport::{Effects, TransportRef};

impl Engine {
    /// Applies `env`, a `sync.ack`, in memory when the connection is negotiated, bound, not
    /// closing and names its own community, and the body is valid; `false` leaves it to the
    /// command pipeline, which answers what is wrong with it. A successful ack is never
    /// answered (§10.5); the members it may concern are all allowed to ack (permissions
    /// §3.0), and a member that was banned or left has a closing connection.
    pub(super) fn fast_ack(
        &mut self,
        tref: &TransportRef,
        env: &CommandEnvelope,
        now: u64,
        out: &mut Effects,
    ) -> bool {
        let Some(conn) = self.conns.get(tref) else {
            return false;
        };
        let live = conn.version.is_some() && !conn.closing && conn.removed.is_none();
        let Some((c, _)) = conn.binding.filter(|_| live) else {
            return false;
        };
        if env.community_id != Some(c) {
            return false;
        }
        let Ok(Command::SyncAck(body)) = Command::parse(&env.kind, env.body.get())
            .and_then(|cmd| cmd.validate_at(now).map(|()| cmd))
        else {
            return false;
        };
        let channels: Vec<_> = body
            .channels
            .iter()
            .map(|x| (x.channel_id, x.seq))
            .collect();
        self.apply_ack(tref, body.member, &channels, now);
        self.hint_resume(tref, &env.kind, now, out);
        true
    }

    /// Frees `tref`'s window with the acked cursors.
    pub(super) fn apply_ack(
        &mut self,
        tref: &TransportRef,
        member: u64,
        channels: &[(ChannelId, u64)],
        now: u64,
    ) {
        if let Some(conn) = self.conns.get_mut(tref) {
            conn.flow.ack(member, channels, now);
        }
    }

    /// Sends `sync.resume_hint` (live) when `tref`'s member missed pushes since it last
    /// caught up (a stall, or events while it was inactive) and was not told yet (§10.5).
    /// Not after `sync.resume` or `session.hello`, which catch up themselves; not to a
    /// hosted bot, whose connection is local.
    pub(super) fn hint_resume(
        &mut self,
        tref: &TransportRef,
        kind: &str,
        now: u64,
        out: &mut Effects,
    ) {
        if matches!(kind, "sync.resume" | "session.hello")
            || tref.0.starts_with(crate::bot_policy::BOT_REF_PREFIX)
        {
            return;
        }
        let Some(conn) = self.conns.get_mut(tref) else {
            return;
        };
        let live = conn.version.is_some() && !conn.closing;
        let Some((c, _)) = conn.binding.filter(|_| live) else {
            return;
        };
        if !conn.flow.owes_hint() {
            return;
        }
        let hint = Event::SyncResumeHint(Empty {});
        match crate::service::event_envelope(&hint, c, None, "live", now, None) {
            Ok(json) => self.send_json(tref, &json, out),
            Err(e) => self.note(format!("sync.resume_hint: {e}")),
        }
    }

    /// Writes the acknowledged member cursors that are due (every one with `force`) in one
    /// transaction.
    pub(crate) fn persist_acks(&mut self, now: u64, force: bool) {
        let due: Vec<_> = self
            .conns
            .iter_mut()
            .filter_map(|s| {
                let (c, m) = s.binding?;
                s.flow.ack_to_persist(now, force).map(|seq| (c, m, seq))
            })
            .collect();
        self.write_acks(&due);
    }

    /// Writes one closing connection's acknowledged member cursor.
    pub(crate) fn persist_ack_of(&mut self, conn: &mut crate::conn::ConnState, now: u64) {
        if let (Some((c, m)), Some(seq)) = (conn.binding, conn.flow.ack_to_persist(now, true)) {
            self.write_acks(&[(c, m, seq)]);
        }
    }

    fn write_acks(&mut self, due: &[(CommunityId, MemberId, u64)]) {
        if due.is_empty() {
            return;
        }
        let written = self.db.transaction(|tx| {
            due.iter()
                .try_for_each(|(c, m, seq)| delivery::persist_ack(tx, *c, *m, *seq))
        });
        if let Err(e) = written {
            self.note(format!("acked cursors: {e}"));
        }
    }
}
