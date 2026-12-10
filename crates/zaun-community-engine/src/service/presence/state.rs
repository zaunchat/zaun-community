//! Live presence (specification §10.5): each connected member's status and activity, in
//! memory only, never stored. Others see `invisible` as `offline`, without an activity, and
//! a member whose connection is not live (inactive for 5 minutes, stalled, closing) as
//! `offline` too.
//!
//! Changes are collected per community and sent as one `signal.presence` list at most every
//! [`presence_ms`] (3 s per started 100 active members, at most 30 s): a list carries only
//! members whose public view differs from the one last sent, so a change and its undoing
//! inside one window (a flap) send nothing, and an `invisible` member's updates never repeat
//! `offline`. A list goes out at once when the community's previous one is older than the
//! window; a member going offline waits 3 s first, so a reconnection that says it is online
//! again shows nothing.

use std::collections::{BTreeSet, HashMap};

use zaun_community_protocol::command::object::Activity;
use zaun_community_protocol::command::signal::PresenceStatus;
use zaun_community_protocol::event::PresenceSignal;

use crate::prelude::*;
use crate::service::signals::state::SIGNAL_MS;

/// The longest interval between two presence lists of one community, ms.
pub const PRESENCE_MAX_MS: u64 = 30_000;

/// The interval between a community's presence lists with `active` active members:
/// `3 s × ceil(active / 100)`, at least 3 s and at most 30 s (§10.5). A list goes to every
/// active member, so its cost grows with their number twice over.
#[must_use]
pub fn presence_ms(active: usize) -> u64 {
    let hundreds = u64::try_from(active.div_ceil(100))
        .unwrap_or(u64::MAX)
        .max(1);
    SIGNAL_MS.saturating_mul(hundreds).min(PRESENCE_MAX_MS)
}

/// What a member set, and whether its connection is live.
#[derive(Debug, Clone)]
struct Entry {
    status: PresenceStatus,
    activity: Option<Activity>,
    live: bool,
}

/// One community's collection window.
#[derive(Debug, Default)]
struct Window {
    /// When the previous list went out.
    flushed_at: Option<u64>,
    /// The interval in force since then ([`presence_ms`]).
    interval: u64,
    /// Members whose presence may have changed since.
    dirty: BTreeSet<MemberId>,
    /// When a member started to go offline, held for a window.
    held_since: Option<u64>,
}

impl Window {
    /// When the collected changes are due.
    fn due(&self) -> Option<u64> {
        if self.dirty.is_empty() {
            return None;
        }
        let after = |at: Option<u64>, ms: u64| at.map_or(0, |t| t.saturating_add(ms));
        Some(after(self.flushed_at, self.interval).max(after(self.held_since, SIGNAL_MS)))
    }
}

/// The presences of one engine.
#[derive(Debug, Default)]
pub struct Presences {
    set: HashMap<(CommunityId, MemberId), Entry>,
    /// What others were last sent of each member not `offline` to them.
    announced: HashMap<(CommunityId, MemberId), PresenceSignal>,
    windows: HashMap<CommunityId, Window>,
}

/// A due list: the community and its changed presences, sorted by member id.
pub type PresenceFlush = (CommunityId, Vec<PresenceSignal>);

/// What everyone else sees of `(status, activity)`.
fn public(m: MemberId, status: PresenceStatus, activity: Option<&Activity>) -> PresenceSignal {
    let status = status.public();
    PresenceSignal {
        member_id: m,
        status,
        activity: (status != PresenceStatus::Offline)
            .then(|| activity.cloned())
            .flatten(),
    }
}

impl Presences {
    /// What others see of `m` now.
    fn shown(&self, c: CommunityId, m: MemberId) -> PresenceSignal {
        match self.set.get(&(c, m)) {
            Some(e) if e.live => public(m, e.status, e.activity.as_ref()),
            _ => public(m, PresenceStatus::Offline, None),
        }
    }

    /// What others were last sent of `m`.
    fn last_sent(&self, c: CommunityId, m: MemberId) -> PresenceSignal {
        self.announced
            .get(&(c, m))
            .cloned()
            .unwrap_or_else(|| public(m, PresenceStatus::Offline, None))
    }

    /// Notes that `m`'s presence may have changed at `now`.
    fn touch(&mut self, c: CommunityId, m: MemberId, now: u64) {
        let shown = self.shown(c, m);
        let going_offline = shown.status == PresenceStatus::Offline
            && self.last_sent(c, m).status != PresenceStatus::Offline;
        let w = self.windows.entry(c).or_default();
        w.dirty.insert(m);
        if going_offline && w.held_since.is_none() {
            w.held_since = Some(now);
        }
    }

    /// Records what `m` sent on a connection that is `live` (a client's `offline` means
    /// `invisible`).
    pub fn set(
        &mut self,
        c: CommunityId,
        m: MemberId,
        status: PresenceStatus,
        activity: Option<Activity>,
        live: bool,
        now: u64,
    ) {
        let status = match status {
            PresenceStatus::Offline => PresenceStatus::Invisible,
            other => other,
        };
        self.set.insert(
            (c, m),
            Entry {
                status,
                activity,
                live,
            },
        );
        self.touch(c, m, now);
    }

    /// Forgets what `m` set: its connection closed, or it began a new session.
    pub fn remove(&mut self, c: CommunityId, m: MemberId, now: u64) {
        if self.set.remove(&(c, m)).is_some() || self.announced.contains_key(&(c, m)) {
            self.touch(c, m, now);
        }
    }

    /// Notes whether `m`'s connection is live (active and not stalled); changes nothing for
    /// a member that set no presence.
    pub fn set_live(&mut self, c: CommunityId, m: MemberId, live: bool, now: u64) {
        let Some(e) = self.set.get_mut(&(c, m)) else {
            return;
        };
        if e.live != live {
            e.live = live;
            self.touch(c, m, now);
        }
    }

    /// Brings every member's liveness up to date: `live(c, m)` is whether a connection of
    /// `m` is live, `None` when it has none left, which forgets what it set.
    pub fn reconcile(&mut self, live: impl Fn(CommunityId, MemberId) -> Option<bool>, now: u64) {
        let keys: Vec<(CommunityId, MemberId)> = self.set.keys().copied().collect();
        for (c, m) in keys {
            match live(c, m) {
                Some(l) => self.set_live(c, m, l, now),
                None => self.remove(c, m, now),
            }
        }
    }

    /// Whether `m` set a presence (or was given one) that is still kept.
    #[must_use]
    pub fn has(&self, c: CommunityId, m: MemberId) -> bool {
        self.set.contains_key(&(c, m))
    }

    /// Whether no member set a presence.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.set.is_empty()
    }

    /// Whether some member's recorded liveness differs from `live(c, m)` (whether a
    /// connection of it is live now): then [`Presences::reconcile`] has work to do.
    #[must_use]
    pub fn stale(&self, live: impl Fn(CommunityId, MemberId) -> bool) -> bool {
        self.set.iter().any(|((c, m), e)| e.live != live(*c, *m))
    }

    /// Whether others see `m` as anything but `offline` now.
    #[must_use]
    pub fn visible(&self, c: CommunityId, m: MemberId) -> bool {
        self.shown(c, m).status != PresenceStatus::Offline
    }

    /// What others see of every member of `c` who is not offline.
    #[must_use]
    pub fn list(&self, c: CommunityId) -> Vec<PresenceSignal> {
        let mut out: Vec<PresenceSignal> = self
            .set
            .keys()
            .filter(|(cc, _)| *cc == c)
            .map(|(_, m)| self.shown(c, *m))
            .filter(|p| p.status != PresenceStatus::Offline)
            .collect();
        out.sort_by_key(|p| p.member_id);
        out
    }

    /// When the next list is due.
    #[must_use]
    pub fn next_due(&self) -> Option<u64> {
        self.windows.values().filter_map(Window::due).min()
    }

    /// The lists due at `now`: per community, every collected member whose public view differs
    /// from the one last sent, which becomes the one sent. A community with nothing to send
    /// keeps its window open. `interval(c)` is how long `c`'s next list then waits.
    pub fn take_due(
        &mut self,
        now: u64,
        interval: impl Fn(CommunityId) -> u64,
    ) -> Vec<PresenceFlush> {
        let due: Vec<CommunityId> = self
            .windows
            .iter()
            .filter(|(_, w)| w.due().is_some_and(|d| d <= now))
            .map(|(c, _)| *c)
            .collect();
        let mut out = Vec::new();
        for c in due {
            let dirty = self
                .windows
                .get_mut(&c)
                .map(|w| {
                    w.held_since = None;
                    std::mem::take(&mut w.dirty)
                })
                .unwrap_or_default();
            let mut changed = Vec::new();
            for m in dirty {
                let shown = self.shown(c, m);
                if shown == self.last_sent(c, m) {
                    continue;
                }
                if shown.status == PresenceStatus::Offline {
                    self.announced.remove(&(c, m));
                } else {
                    self.announced.insert((c, m), shown.clone());
                }
                changed.push(shown);
            }
            if !changed.is_empty() {
                if let Some(w) = self.windows.get_mut(&c) {
                    w.flushed_at = Some(now);
                    w.interval = interval(c);
                }
                out.push((c, changed));
            }
        }
        out
    }

    /// Drops the windows of communities with nothing collected and no list within their
    /// interval.
    pub fn sweep(&mut self, now: u64) {
        self.windows.retain(|_, w| {
            !w.dirty.is_empty()
                || w.flushed_at
                    .is_some_and(|f| now < f.saturating_add(w.interval))
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use zaun_community_protocol::command::object::ActivityType;

    fn c() -> CommunityId {
        CommunityId::from_bytes([1; 32])
    }

    fn member(n: u8) -> MemberId {
        MemberId::from_bytes([n; 16])
    }

    fn statuses(list: &[PresenceSignal]) -> Vec<PresenceStatus> {
        list.iter().map(|p| p.status).collect()
    }

    #[test]
    fn invisible_is_offline_to_others() {
        let m = member(2);
        let mut p = Presences::default();
        let game = Activity {
            kind: ActivityType::Playing,
            name: "chess".into(),
            details: None,
            state: None,
            url: None,
            started_at: None,
            emoji: None,
        };
        p.set(c(), m, PresenceStatus::Dnd, Some(game.clone()), true, 0);
        let sent = p.take_due(0, |_| SIGNAL_MS);
        assert_eq!(sent.len(), 1);
        let shown = &sent[0].1[0];
        assert_eq!(
            (shown.status, shown.activity.clone()),
            (PresenceStatus::Dnd, Some(game.clone()))
        );
        assert_eq!(p.list(c()).len(), 1);
        p.set(c(), m, PresenceStatus::Invisible, Some(game), true, 10);
        assert!(p.list(c()).is_empty());
        // Held one window, then one `offline` without the activity.
        assert!(p.take_due(SIGNAL_MS, |_| SIGNAL_MS).is_empty());
        let sent = p.take_due(10 + SIGNAL_MS, |_| SIGNAL_MS);
        assert_eq!(sent[0].1[0].activity, None);
        assert_eq!(statuses(&sent[0].1), [PresenceStatus::Offline]);
        // Invisible again: nothing changes for others.
        p.set(c(), m, PresenceStatus::Invisible, None, true, 20_000);
        assert!(p.take_due(30_000, |_| SIGNAL_MS).is_empty());
        p.remove(c(), m, 40_000);
        assert!(
            p.take_due(50_000, |_| SIGNAL_MS).is_empty(),
            "already offline to others"
        );
    }

    #[test]
    fn one_list_per_window_and_flaps_are_dropped() {
        let mut p = Presences::default();
        p.set(c(), member(1), PresenceStatus::Online, None, true, 0);
        assert_eq!(
            p.take_due(0, |_| SIGNAL_MS).len(),
            1,
            "the first change goes out at once"
        );
        p.set(c(), member(2), PresenceStatus::Idle, None, true, 1);
        p.set(c(), member(3), PresenceStatus::Online, None, true, 2);
        assert_eq!(p.next_due(), Some(SIGNAL_MS));
        assert!(p.take_due(SIGNAL_MS - 1, |_| SIGNAL_MS).is_empty());
        let sent = p.take_due(SIGNAL_MS, |_| SIGNAL_MS);
        let ids: Vec<MemberId> = sent[0].1.iter().map(|s| s.member_id).collect();
        assert_eq!(ids, [member(2), member(3)]);
        // Member 1 drops off and comes back inside a window: nothing to send.
        p.remove(c(), member(1), 10_000);
        p.set(c(), member(1), PresenceStatus::Online, None, true, 10_500);
        assert!(p.take_due(20_000, |_| SIGNAL_MS).is_empty());
        assert_eq!(p.next_due(), None);
        // Inactive, then live again.
        p.set_live(c(), member(2), false, 30_000);
        assert_eq!(p.next_due(), Some(30_000 + SIGNAL_MS));
        let sent = p.take_due(30_000 + SIGNAL_MS, |_| SIGNAL_MS);
        assert_eq!(statuses(&sent[0].1), [PresenceStatus::Offline]);
        p.set_live(c(), member(2), true, 40_000);
        let sent = p.take_due(40_000, |_| SIGNAL_MS);
        assert_eq!(statuses(&sent[0].1), [PresenceStatus::Idle]);
    }

    #[test]
    fn a_member_without_a_connection_left_goes_offline_and_is_forgotten() {
        let mut p = Presences::default();
        p.set(c(), member(1), PresenceStatus::Online, None, true, 0);
        p.set(c(), member(2), PresenceStatus::Dnd, None, true, 0);
        p.take_due(0, |_| SIGNAL_MS);
        // Member 1's connection went without `on_closed`; member 2's is still live.
        p.reconcile(|_, m| (m == member(2)).then_some(true), 10_000);
        let sent = p.take_due(10_000 + SIGNAL_MS, |_| SIGNAL_MS);
        assert_eq!(sent[0].1.len(), 1);
        assert_eq!(sent[0].1[0].member_id, member(1));
        assert_eq!(statuses(&sent[0].1), [PresenceStatus::Offline]);
        assert_eq!(p.list(c()).len(), 1);
        assert!(!p.set.contains_key(&(c(), member(1))));
    }
}
