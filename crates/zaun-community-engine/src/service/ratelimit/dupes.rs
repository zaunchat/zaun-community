//! Repeated messages (specification §12 "Rate limits"): the same text, or nearly the same,
//! from one member more than `duplicates` times within `duplicate_window_ms` is refused with
//! `reason: "duplicate"`. Nearly the same: compared on its letters and digits only,
//! lower-cased, so "Buy now!!", "BUY  NOW" and "buy now" are one text, while "level 4" and
//! "level 5" are two (counters are how people and bots post updates; a spammer who adds one
//! still meets the message budget). A text with neither (emoji only) is compared as written.
//! Only a fingerprint is kept, never the text.

use std::collections::HashMap;
use std::hash::{DefaultHasher, Hash, Hasher};

use crate::prelude::*;
use crate::service::ratelimit::abuse::AbuseConfig;

/// Recent messages kept per member: the most `duplicates` can be set to.
pub const RING: usize = 8;

/// The fingerprint of `text`, or `None` for an empty one.
#[must_use]
pub fn fingerprint(text: &str) -> Option<u64> {
    let mut letters = DefaultHasher::new();
    let mut any = false;
    for c in text.chars().filter(|c| c.is_alphanumeric()) {
        for l in c.to_lowercase() {
            l.hash(&mut letters);
            any = true;
        }
    }
    if any {
        return Some(letters.finish());
    }
    let raw = text.trim();
    if raw.is_empty() {
        return None;
    }
    let mut h = DefaultHasher::new();
    0xFEu8.hash(&mut h);
    raw.hash(&mut h);
    Some(h.finish())
}

/// One member's recent fingerprints and when each was accepted.
#[derive(Debug, Clone, Copy, Default)]
struct Ring {
    slots: [(u64, u64); RING],
    next: usize,
}

/// Recent messages by member. Eviction: [`Dupes::sweep`] drops members whose newest message
/// left the window.
#[derive(Debug, Default)]
pub struct Dupes {
    members: HashMap<(CommunityId, MemberId), Ring>,
}

impl Dupes {
    /// `Err(wait_ms)` when `fp` was already accepted `duplicates` times in the window.
    ///
    /// # Errors
    /// How long until the oldest copy leaves the window.
    pub fn check(
        &self,
        who: (CommunityId, MemberId),
        fp: u64,
        now: u64,
        cfg: &AbuseConfig,
    ) -> Result<(), u64> {
        let Some(ring) = self.members.get(&who) else {
            return Ok(());
        };
        let window = cfg.duplicate_window_ms;
        let recent = ring
            .slots
            .iter()
            .filter(|(f, at)| *f == fp && *at > 0 && at.saturating_add(window) > now);
        let (count, oldest) =
            recent.fold((0usize, u64::MAX), |(n, o), (_, at)| (n + 1, o.min(*at)));
        if cfg.duplicates == 0 || count < usize::from(cfg.duplicates) {
            return Ok(());
        }
        Err(oldest.saturating_add(window).saturating_sub(now).max(1))
    }

    /// Notes that `who` posted `fp` at `now`.
    pub fn record(&mut self, who: (CommunityId, MemberId), fp: u64, now: u64) {
        let ring = self.members.entry(who).or_default();
        ring.slots[ring.next] = (fp, now.max(1));
        ring.next = (ring.next + 1) % RING;
    }

    /// Forgets members with nothing in the window at `now`.
    pub fn sweep(&mut self, now: u64, cfg: &AbuseConfig) {
        let window = cfg.duplicate_window_ms;
        self.members.retain(|_, r| {
            r.slots
                .iter()
                .any(|(_, at)| at.saturating_add(window) > now)
        });
    }
}

impl crate::service::ratelimit::limiter::Limiter {
    /// Refuses `who`'s post of fingerprint `fp` at `now` as a repeat.
    ///
    /// # Errors
    /// `RATE_LIMITED{scope: "member", category: "messages", reason: "duplicate"}`.
    pub fn duplicate(
        &mut self,
        who: (CommunityId, MemberId),
        fp: u64,
        now: u64,
    ) -> Result<(), ErrorBody> {
        use zaun_community_protocol::envelope::{RateCategory as K, RateScope, Reason};
        let Err(wait) = self.dupes.check(who, fp, now, &self.abuse) else {
            return Ok(());
        };
        let e = ErrorBody::rate_limited_because(
            wait,
            RateScope::Member,
            Some(K::Messages),
            Reason::Duplicate,
        );
        let sender = crate::service::ratelimit::limiter::Who::Member(who.0, who.1);
        Err(self.refuse(Some(sender), ("member", K::Messages), e, now))
    }

    /// `who`'s post of fingerprint `fp` was accepted at `now`.
    pub fn posted(&mut self, who: (CommunityId, MemberId), fp: u64, now: u64) {
        self.dupes.record(who, fp, now);
    }
}
