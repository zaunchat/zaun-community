//! Ephemeral signal state (specification §10.5), in memory only and never stored: the
//! per-member throttle and each channel's typists. The host's list of a channel's typists is
//! authoritative: each typist expires [`TYPING_TTL_MS`] after its last signal, and every change
//! goes out as the channel's whole list under a new `typing_seq`. A stop, an expiry or a post
//! goes at once; a new typist or a refresh at most once per [`SIGNAL_MS`]. The channel a
//! connection views is kept with its flow (`conn::Digest`), so it ends with the session.

use std::collections::HashMap;

use crate::prelude::*;

/// At most one signal per member per channel, and one coalesced typing list per channel for
/// starts and refreshes, per this many ms (§10.5, §12).
pub const SIGNAL_MS: u64 = 3_000;
/// A typist leaves the list this long after its last signal (a client refreshes every 3 s
/// while typing).
pub const TYPING_TTL_MS: u64 = zaun_community_protocol::limits::TYPING_TTL_MS;

#[derive(Debug, Default)]
struct Typing {
    /// Each typist and when it expires. Eviction: at its expiry, its stop, or its post.
    typists: Vec<(MemberId, u64)>,
    /// The list last sent.
    sent: Vec<MemberId>,
    flushed_at: Option<u64>,
    /// A start or refresh since the last list: goes once the coalescing window allows.
    dirty: bool,
    /// A stop, an expiry or a post since the last list: goes at once.
    urgent: bool,
}

/// The signal state of one engine.
#[derive(Debug, Default)]
pub struct Signals {
    last: HashMap<(CommunityId, MemberId, Option<ChannelId>), u64>,
    /// Eviction: a channel without typists, nothing to send and its window past (`sweep`).
    typing: HashMap<(CommunityId, ChannelId), Typing>,
    /// The last `typing_seq` given: increasing across channels, and across restarts (it is
    /// never below the clock).
    seq: u64,
}

/// A typing list to deliver: the channel, its `typing_seq`, the list sent before and now.
pub type Flush = (CommunityId, ChannelId, u64, Vec<MemberId>, Vec<MemberId>);

impl Signals {
    /// Accepts one signal of `m` for `ch` (`None`: presence) at most every [`SIGNAL_MS`].
    pub fn allow(&mut self, c: CommunityId, m: MemberId, ch: Option<ChannelId>, now: u64) -> bool {
        let last = self.last.entry((c, m, ch)).or_insert(0);
        if *last != 0 && now < last.saturating_add(SIGNAL_MS) {
            return false;
        }
        *last = now.max(1);
        true
    }

    /// Forgets a member whose connection closed.
    pub fn forget(&mut self, c: CommunityId, m: MemberId) {
        self.last.retain(|k, _| (k.0, k.1) != (c, m));
    }

    /// Whether `m` is among `ch`'s typists: a stop from it is never throttled.
    #[must_use]
    pub fn is_typing(&self, c: CommunityId, ch: ChannelId, m: MemberId) -> bool {
        self.typing
            .get(&(c, ch))
            .is_some_and(|t| t.typists.iter().any(|(x, _)| *x == m))
    }

    /// Records that `m` types in `ch` at `now` (a start or a refresh).
    pub fn typed(&mut self, c: CommunityId, ch: ChannelId, m: MemberId, now: u64) {
        let t = self.typing.entry((c, ch)).or_default();
        let until = now.saturating_add(TYPING_TTL_MS);
        match t.typists.iter_mut().find(|(x, _)| *x == m) {
            Some(entry) => entry.1 = until,
            None => t.typists.push((m, until)),
        }
        t.dirty = true;
    }

    /// `m` stopped typing in `ch` (a stop, or it posted there): it leaves the list at once, and
    /// its next start is not held back by the 3 s throttle.
    pub fn stopped(&mut self, c: CommunityId, ch: ChannelId, m: MemberId) {
        self.last.remove(&(c, m, Some(ch)));
        if let Some(t) = self.typing.get_mut(&(c, ch)) {
            let before = t.typists.len();
            t.typists.retain(|(x, _)| *x != m);
            t.urgent |= t.typists.len() != before;
        }
    }

    /// The channels whose list is due at `now`: expired typists leave first.
    pub fn take_due(&mut self, now: u64) -> Vec<Flush> {
        let mut out = Vec::new();
        for ((c, ch), t) in &mut self.typing {
            let before = t.typists.len();
            t.typists.retain(|(_, until)| *until > now);
            t.urgent |= t.typists.len() != before;
            let window = t
                .flushed_at
                .is_none_or(|f| now >= f.saturating_add(SIGNAL_MS));
            if !(t.urgent || (t.dirty && window)) {
                continue;
            }
            self.seq = self.seq.saturating_add(1).max(now);
            t.flushed_at = Some(now);
            t.dirty = false;
            t.urgent = false;
            let list: Vec<MemberId> = t.typists.iter().map(|(m, _)| *m).collect();
            let before = std::mem::replace(&mut t.sent, list.clone());
            out.push((*c, *ch, self.seq, before, list));
        }
        out
    }

    /// When the next typing list is due: an expiry, or a coalesced start or refresh.
    #[must_use]
    pub fn next_due(&self) -> Option<u64> {
        self.typing
            .values()
            .flat_map(|t| {
                let coalesced = t
                    .dirty
                    .then(|| t.flushed_at.map_or(0, |f| f.saturating_add(SIGNAL_MS)));
                let urgent = t.urgent.then_some(0);
                let expiry = t.typists.iter().map(|(_, until)| *until).min();
                [coalesced, urgent, expiry].into_iter().flatten()
            })
            .min()
    }

    /// Drops throttle entries and idle channels older than [`SIGNAL_MS`].
    pub fn sweep(&mut self, now: u64) {
        let fresh = |at: u64| now < at.saturating_add(SIGNAL_MS);
        self.last.retain(|_, at| fresh(*at));
        self.typing.retain(|_, t| {
            !t.typists.is_empty() || t.dirty || t.urgent || t.flushed_at.is_some_and(fresh)
        });
    }
}
