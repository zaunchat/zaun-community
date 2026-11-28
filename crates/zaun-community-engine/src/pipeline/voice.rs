//! Keeping voice stays honest (specification §8.12): after commands that can change access,
//! when a connection closes and once a second, end the stays that may no longer last.

use std::collections::HashSet;

use zaun_community_protocol::ids::{CommunityId, MemberId};

use crate::Engine;
use crate::repo::voice;
use crate::service::{ServiceError, voice_reconcile};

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

    /// Reconciles every community with a stay.
    pub(crate) fn voice_sweep(&mut self, now: u64) {
        match voice::communities(self.db.conn()) {
            Ok(list) => {
                for c in list {
                    self.voice_reconcile(c, now);
                }
            }
            Err(e) => self.note(format!("voice sweep: {e}")),
        }
    }

    /// Ends the stays in `c` that may no longer last and pushes the events.
    pub(crate) fn voice_reconcile(&mut self, c: CommunityId, now: u64) {
        let live: HashSet<(MemberId, i64)> = self
            .conns
            .iter()
            .filter(|s| !s.closing)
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
