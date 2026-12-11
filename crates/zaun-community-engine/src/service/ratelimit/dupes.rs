//! Repeated messages (specification §12 "Rate limits"): the same text, or nearly the same,
//! from one member more than `duplicates` times within `duplicate_window_ms` is refused with
//! `reason: "duplicate"`. Nearly the same: compared on its letters and digits only,
//! lower-cased, so "Buy now!!", "BUY  NOW" and "buy now" are one text, while "level 4" and
//! "level 5" are two. A text with neither (emoji only) is compared as written.
//!
//! Near-duplicates are counted apart, by their shape: the text with every word that holds a
//! digit, every word of one or two letters and every link stood in for by a placeholder, so
//! "spam 1", "spam 2" and "SPAM 37!" are one shape, and so are "buy now 12 x" and "buy now 99
//! q". More than `near_duplicates` messages of one shape within the window are refused the
//! same way. Built not to catch people talking: a text only has a shape when something in it
//! varies and at least four letters of fixed words stay (never a plain number, so a counting
//! game's "37" never counts, nor "ok 1", "+1" or a bare link), never past 300 characters (a
//! long message is its own), and never with a code block (code differs in numbers only).
//! Moderators, the owner and bots are never counted (`pipeline/limits.rs`).
//!
//! Only fingerprints are kept, never the text.

use std::collections::HashMap;
use std::hash::{DefaultHasher, Hash, Hasher};

use crate::prelude::*;
use crate::service::ratelimit::abuse::AbuseConfig;

/// Recent messages kept per member: the most `duplicates` can be set to.
pub const RING: usize = 8;
/// Recent shapes kept per member: the most `near_duplicates` can be set to.
pub const SHAPE_RING: usize = 16;
/// Longest text that has a shape, in characters.
pub const SHAPE_MAX_CHARS: usize = 300;
/// Fewest letters of fixed words a shape keeps.
pub const SHAPE_MIN_LETTERS: usize = 4;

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

/// The shape of `text` (see the module), or `None` when it has none.
#[must_use]
pub fn shape(text: &str) -> Option<u64> {
    if text.len() > SHAPE_MAX_CHARS * 4
        || text.chars().count() > SHAPE_MAX_CHARS
        || text.contains("```")
    {
        return None;
    }
    let mut h = DefaultHasher::new();
    0xA5u8.hash(&mut h);
    let (mut letters, mut varies) = (0usize, false);
    for word in text.split_whitespace() {
        if word.contains("://") {
            '#'.hash(&mut h);
            varies = true;
            continue;
        }
        for token in word.split(|c: char| !c.is_alphanumeric()) {
            if token.is_empty() {
                continue;
            }
            let n = token.chars().count();
            if token.chars().any(char::is_numeric) {
                '#'.hash(&mut h);
                varies = true;
            } else if n <= 2 {
                '~'.hash(&mut h);
                varies = true;
            } else {
                for c in token.chars() {
                    for l in c.to_lowercase() {
                        l.hash(&mut h);
                    }
                }
                ' '.hash(&mut h);
                letters += n;
            }
        }
    }
    (varies && letters >= SHAPE_MIN_LETTERS).then(|| h.finish())
}

/// One member's recent fingerprints and when each was accepted.
#[derive(Debug, Clone, Copy)]
struct Ring<const N: usize> {
    slots: [(u64, u64); N],
    next: usize,
}

impl<const N: usize> Default for Ring<N> {
    fn default() -> Self {
        Self {
            slots: [(0, 0); N],
            next: 0,
        }
    }
}

impl<const N: usize> Ring<N> {
    /// `Err(wait_ms)` when `fp` is already in the ring `limit` times within `window` of
    /// `now`; 0 = no limit.
    fn check(&self, fp: u64, now: u64, window: u64, limit: u8) -> Result<(), u64> {
        let recent = self
            .slots
            .iter()
            .filter(|(f, at)| *f == fp && *at > 0 && at.saturating_add(window) > now);
        let (count, oldest) =
            recent.fold((0usize, u64::MAX), |(n, o), (_, at)| (n + 1, o.min(*at)));
        if limit == 0 || count < usize::from(limit) {
            return Ok(());
        }
        Err(oldest.saturating_add(window).saturating_sub(now).max(1))
    }

    fn record(&mut self, fp: u64, now: u64) {
        self.slots[self.next] = (fp, now.max(1));
        self.next = (self.next + 1) % N;
    }

    fn live(&self, now: u64, window: u64) -> bool {
        self.slots
            .iter()
            .any(|(_, at)| at.saturating_add(window) > now)
    }
}

/// Recent messages and shapes by member. Eviction: [`Dupes::sweep`] drops members whose
/// newest message left the window.
#[derive(Debug, Default)]
pub struct Dupes {
    members: HashMap<(CommunityId, MemberId), Ring<RING>>,
    shapes: HashMap<(CommunityId, MemberId), Ring<SHAPE_RING>>,
}

/// A post as the duplicate checks see it: its fingerprint and its shape, if any.
pub type Prints = (u64, Option<u64>);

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
        self.members.get(&who).map_or(Ok(()), |r| {
            r.check(fp, now, cfg.duplicate_window_ms, cfg.duplicates)
        })
    }

    /// `Err(wait_ms)` when `shape` was already accepted `near_duplicates` times in the
    /// window.
    ///
    /// # Errors
    /// How long until the oldest message of that shape leaves the window.
    pub fn check_shape(
        &self,
        who: (CommunityId, MemberId),
        shape: u64,
        now: u64,
        cfg: &AbuseConfig,
    ) -> Result<(), u64> {
        self.shapes.get(&who).map_or(Ok(()), |r| {
            r.check(shape, now, cfg.duplicate_window_ms, cfg.near_duplicates)
        })
    }

    /// Notes that `who` posted `fp` at `now`.
    pub fn record(&mut self, who: (CommunityId, MemberId), fp: u64, now: u64) {
        self.members.entry(who).or_default().record(fp, now);
    }

    /// Notes that `who` posted a text of `shape` at `now`.
    pub fn record_shape(&mut self, who: (CommunityId, MemberId), shape: u64, now: u64) {
        self.shapes.entry(who).or_default().record(shape, now);
    }

    /// Forgets members with nothing in the window at `now`.
    pub fn sweep(&mut self, now: u64, cfg: &AbuseConfig) {
        let window = cfg.duplicate_window_ms;
        self.members.retain(|_, r| r.live(now, window));
        self.shapes.retain(|_, r| r.live(now, window));
    }
}

impl crate::service::ratelimit::limiter::Limiter {
    /// Refuses `who`'s post of `prints` at `now` as a repeat or a near-duplicate.
    ///
    /// # Errors
    /// `RATE_LIMITED{scope: "member", category: "messages", reason: "duplicate"}`.
    pub fn duplicate(
        &mut self,
        who: (CommunityId, MemberId),
        (fp, shape): Prints,
        now: u64,
    ) -> Result<(), ErrorBody> {
        use zaun_community_protocol::envelope::{RateCategory as K, RateScope, Reason};
        let exact = self.dupes.check(who, fp, now, &self.abuse);
        let near = match shape {
            Some(s) => self.dupes.check_shape(who, s, now, &self.abuse),
            None => Ok(()),
        };
        let (rule, wait) = match (exact, near) {
            (Ok(()), Ok(())) => return Ok(()),
            (Err(wait), _) => ("member", wait),
            (Ok(()), Err(wait)) => ("member_shape", wait),
        };
        let e = ErrorBody::rate_limited_because(
            wait,
            RateScope::Member,
            Some(K::Messages),
            Reason::Duplicate,
        );
        let sender = crate::service::ratelimit::limiter::Who::Member(who.0, who.1);
        Err(self.refuse(Some(sender), (rule, K::Messages), e, now))
    }

    /// `who`'s post of `prints` was accepted at `now`.
    pub fn posted(&mut self, who: (CommunityId, MemberId), (fp, shape): Prints, now: u64) {
        self.dupes.record(who, fp, now);
        if let Some(s) = shape {
            self.dupes.record_shape(who, s, now);
        }
    }
}
