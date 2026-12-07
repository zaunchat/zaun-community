//! Requests awaiting a response, with their exact envelope text for byte-identical retries
//! (§7.3).

use std::fmt;

use zeroize::Zeroizing;

use super::RetryPolicy;
use crate::ids::{CommunityId, Nonce, RequestId};

/// Why the session sent a request, which decides how its response is handled.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Origin {
    /// A caller's command: its response is reported.
    User,
    /// `session.hello` with its fresh nonce.
    Hello(Nonce),
    /// A `sync.resume` the session sent itself after a gap, or a `sync.events` continuing a
    /// stream one left with `has_more`.
    Resume,
}

/// One unanswered request. The envelope text may hold secrets (`invite.redeem`), so it is
/// zeroized on drop and never shown by `Debug`.
pub(super) struct Pending {
    pub(super) kind: &'static str,
    pub(super) community: Option<CommunityId>,
    pub(super) text: Zeroizing<String>,
    pub(super) origin: Origin,
    pub(super) first_ms: u64,
    pub(super) attempt: u32,
    pub(super) next_ms: u64,
    /// `next_ms` is the retry time of a transient error (§7.3): the host answered, so the
    /// resend goes out then, however busy the host is.
    pub(super) refused: bool,
    /// Sent right behind this session's hello (§6.3 "Pipelined resumption"): not resent after
    /// the welcome, and its answer counts only once the welcome verified.
    pub(super) early: bool,
}

impl fmt::Debug for Pending {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Pending")
            .field("kind", &self.kind)
            .field("text_len", &self.text.len())
            .field("origin", &self.origin)
            .field("attempt", &self.attempt)
            .field("next_ms", &self.next_ms)
            .finish()
    }
}

/// What [`PendingTable::due`] found.
#[derive(Debug, Default)]
pub(super) struct Due {
    /// Requests to send again now.
    pub(super) resend: Vec<RequestId>,
    /// Requests abandoned after the give-up time.
    pub(super) expired: Vec<(RequestId, Pending)>,
}

/// Unanswered requests in sending order.
#[derive(Debug, Default)]
pub(super) struct PendingTable {
    entries: Vec<(RequestId, Pending)>,
}

impl PendingTable {
    pub(super) fn insert(&mut self, id: RequestId, pending: Pending) {
        self.entries.push((id, pending));
    }

    pub(super) fn remove(&mut self, id: &RequestId) -> Option<Pending> {
        let i = self.entries.iter().position(|(k, _)| k == id)?;
        Some(self.entries.remove(i).1)
    }

    pub(super) fn get_mut(&mut self, id: &RequestId) -> Option<&mut Pending> {
        self.entries
            .iter_mut()
            .find_map(|(k, p)| (k == id).then_some(p))
    }

    /// Removes every request whose origin matches `pred`.
    pub(super) fn remove_where(&mut self, pred: impl Fn(&Origin) -> bool) {
        self.entries.retain(|(_, p)| !pred(&p.origin));
    }

    /// Removes every request `pred` matches.
    pub(super) fn remove_matching(&mut self, pred: impl Fn(&Pending) -> bool) {
        self.entries.retain(|(_, p)| !pred(p));
    }

    /// Whether request `id` is unanswered.
    pub(super) fn contains(&self, id: &RequestId) -> bool {
        self.entries.iter().any(|(k, _)| k == id)
    }

    /// Puts off every request's next send to `at_ms` at the earliest.
    pub(super) fn defer_all(&mut self, at_ms: u64) {
        for (_, p) in &mut self.entries {
            p.next_ms = p.next_ms.max(at_ms);
        }
    }

    /// Number of unanswered requests.
    pub(super) fn len(&self) -> usize {
        self.entries.len()
    }

    /// Expired requests, and those due at `now_ms` ([`RetryPolicy::resend_now`], the host
    /// last heard at `heard_ms`). When `ready` is false only the hello may be resent:
    /// commands wait for a verified welcome (§6.2, §6.3).
    pub(super) fn due(
        &mut self,
        now_ms: u64,
        policy: &RetryPolicy,
        ready: bool,
        heard_ms: Option<u64>,
    ) -> Due {
        let mut due = Due::default();
        let (expired, kept) = std::mem::take(&mut self.entries)
            .into_iter()
            .partition(|(_, p)| policy.expired(p.first_ms, now_ms));
        due.expired = expired;
        self.entries = kept;
        for (id, p) in &self.entries {
            let allowed = ready || matches!(p.origin, Origin::Hello(_));
            let heard = if p.refused { None } else { heard_ms };
            if allowed && policy.resend_now(p.next_ms, heard, now_ms) {
                due.resend.push(*id);
            }
        }
        due
    }

    /// Ids of every request except hellos and those sent behind the latest one, oldest first
    /// (for the resend after a welcome).
    pub(super) fn commands(&self) -> Vec<RequestId> {
        self.entries
            .iter()
            .filter(|(_, p)| !matches!(p.origin, Origin::Hello(_)) && !p.early)
            .map(|(id, _)| *id)
            .collect()
    }

    /// A new hello: what went behind the previous one is resent after the new welcome.
    pub(super) fn clear_early(&mut self) {
        for (_, p) in &mut self.entries {
            p.early = false;
        }
    }

    /// Whether `id` went behind the latest hello.
    pub(super) fn is_early(&self, id: &RequestId) -> bool {
        self.entries.iter().any(|(i, p)| i == id && p.early)
    }
}
