//! Keeping voice stays honest (specification §8.12): after commands that can change access,
//! when a connection closes and once a second, end the stays that may no longer last.
//!
//! A member's tab can close without a word: its SimpleX connection stays open, so the stay
//! would last until the member came back. So a stay also ends when its connection is
//! unreachable: the host sent it something and heard nothing back (no command, no ack) for
//! [`VOICE_UNREACHABLE_MS`], or it sent nothing for [`ACTIVE_MS`]. A connection quiet both
//! ways for [`VOICE_PROBE_MS`] is sent its member's own `voice.updated`, which a client
//! still there acks within 30 s (§10.5). Hosted bots' local connections are exempt: they
//! never vanish unnoticed.

use std::collections::HashSet;

use zaun_community_protocol::ids::{CommunityId, MemberId};

use crate::Engine;
use crate::bot_policy::BOT_REF_PREFIX;
use crate::conn::{ACTIVE_MS, ConnState};
use crate::repo::voice;
use crate::service::{ServiceError, voice_probe, voice_reconcile};

/// A stay ends (`disconnected`) when its connection has said nothing this long since the
/// host sent it something: a client acks within 30 s of any frame (§10.5), and this leaves
/// as long again for the relays.
pub const VOICE_UNREACHABLE_MS: u64 = 60_000;
/// A stay's connection that sent nothing for this long, with nothing in flight, is probed.
pub const VOICE_PROBE_MS: u64 = 30_000;

/// Whether `s` may keep a voice stay: open, and a bot's or still answering.
fn reachable(s: &ConnState, now: u64) -> bool {
    !s.closing
        && (s.tref.0.starts_with(BOT_REF_PREFIX)
            || (s
                .flow
                .owed_since()
                .is_none_or(|t| now.saturating_sub(t) < VOICE_UNREACHABLE_MS)
                && now.saturating_sub(s.flow.last_active_ms) < ACTIVE_MS))
}

/// Command families that never change who may be in voice: no reconcile after them.
const NO_ACCESS_CHANGE: &[&str] = &[
    "message.",
    "reaction.",
    "attachment.",
    "sync.",
    "audit.",
    "report.",
    "invite.list",
    "invite.uses",
    "voice.signal",
    "voice.keys",
    "voice.keys.request",
];

impl Engine {
    /// After a command of type `kind` in community `c`.
    pub(super) fn voice_after(&mut self, kind: &str, c: Option<CommunityId>, now: u64) {
        if NO_ACCESS_CHANGE.iter().any(|p| kind.starts_with(p)) {
            return;
        }
        if let Some(c) = c {
            self.voice_reconcile(c, now);
        }
    }

    /// Probes quiet stays and reconciles every community with a stay.
    pub(crate) fn voice_sweep(&mut self, now: u64) {
        match voice::communities(self.db.conn()) {
            Ok(list) => {
                for c in list {
                    self.voice_probe(c, now);
                    self.voice_reconcile(c, now);
                }
            }
            Err(e) => self.note(format!("voice sweep: {e}")),
        }
    }

    /// Sends each quiet member stay in `c` its probe.
    fn voice_probe(&mut self, c: CommunityId, now: u64) {
        let stays = match voice::of_community(self.db.conn(), c) {
            Ok(stays) => stays,
            Err(e) => {
                self.note(format!("voice probe: {e}"));
                return;
            }
        };
        for rec in stays {
            let quiet = self.conns.of_member(c, rec.member).is_some_and(|s| {
                s.conn_id == rec.conn_id
                    && !s.tref.0.starts_with(BOT_REF_PREFIX)
                    && s.pushable(now)
                    && s.flow.owed_since().is_none()
                    && s.flow.queue.is_empty()
                    && now.saturating_sub(s.flow.last_active_ms) >= VOICE_PROBE_MS
            });
            if !quiet {
                continue;
            }
            match voice_probe(self.db.conn(), c, &rec, now) {
                Ok(event) => self.push_live(&event, now),
                Err(e) => self.note(format!("voice probe: {e:?}")),
            }
        }
    }

    /// Ends the stays in `c` that may no longer last and pushes the events.
    pub(crate) fn voice_reconcile(&mut self, c: CommunityId, now: u64) {
        let live: HashSet<(MemberId, i64)> = self
            .conns
            .iter()
            .filter(|s| reachable(s, now))
            .filter_map(|s| match s.binding {
                Some((bc, m)) if bc == c => Some((m, s.conn_id)),
                _ => None,
            })
            .collect();
        let result: Result<_, ServiceError> = self
            .db
            .transaction(|tx| voice_reconcile(tx, c, now, |m, id| live.contains(&(m, id))));
        match result {
            Ok(events) => {
                for e in &events {
                    self.push_live(e, now);
                }
            }
            Err(e) => self.note(format!("voice reconcile: {e:?}")),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::transport::TransportRef;

    #[test]
    fn only_members_connections_go_unreachable() {
        let conn = |r: &str| {
            let mut s = ConnState::new(1, TransportRef(r.to_owned()), 48);
            s.flow.start_session(0);
            s.flow.record(1, Some(5), Vec::new(), 1);
            s
        };
        let (mut member, bot) = (conn("7"), conn("bot:AAAAAAAAAAAAAAAAAAAAAA"));
        assert!(reachable(&member, VOICE_UNREACHABLE_MS));
        assert!(!reachable(&member, VOICE_UNREACHABLE_MS + 1));
        // Any sign of life after it was sent counts, even an ack that covers none of it.
        member.flow.ack(0, &[], 1_000);
        assert!(reachable(&member, VOICE_UNREACHABLE_MS + 500));
        member.flow.record(1, None, Vec::new(), 2_000);
        assert!(!reachable(&member, VOICE_UNREACHABLE_MS + 2_000));
        // A bot playing for hours is never "silent" in this sense.
        assert!(reachable(&bot, 10 * ACTIVE_MS));
        let mut closing = conn("8");
        closing.closing = true;
        assert!(!reachable(&closing, 0));
    }
}
