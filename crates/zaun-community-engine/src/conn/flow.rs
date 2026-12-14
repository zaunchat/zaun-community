//! Flow control for `direct_simplex` delivery (specification §10.5, ADR-0009).
//!
//! The window counts transport (SMP) messages: every response, event and fragment sent to a
//! bound member. A message stays in flight until an ack covers every event in it; responses
//! and live events carry no sequence and are covered by the next ack.

use std::collections::{BTreeMap, BTreeSet, VecDeque};

use zaun_community_protocol::ids::ChannelId;

use crate::conn::digest::Digest;

/// A member is active while it sent a command or ack within this many ms (§10.5).
pub const ACTIVE_MS: u64 = 5 * 60_000;
/// A member with frames in flight and no ack for this long is stalled (§10.5).
pub const STALL_MS: u64 = 2 * 60_000;
/// Events queued for one member beyond this stall it (bounded memory).
pub const QUEUE_MAX: usize = 1_000;
/// A member still owed a catch-up is told again after this long (its resume may have been
/// lost, or refused while it was pending or suspended).
pub const HINT_AGAIN_MS: u64 = 60_000;
/// An ack that leaves uncovered a frame sent this long ago means the frame was lost (a
/// client acks within 15 s of receiving one): the member is sent `sync.resume_hint` at once
/// (§10.5).
pub const LOST_MS: u64 = 30_000;
/// Signal-only messages sent to a connection since its last ack or command, at most; more
/// are dropped (§10.5): a member that went away cannot be sent past its SMP queue.
pub const SIGNALS_UNACKED_MAX: u32 = 8;
/// The acknowledged member cursor is written to `delivery_state` at most this often while
/// the connection lasts, and when it closes.
pub const PERSIST_ACK_MS: u64 = 30_000;
/// With `ack.prompt` (§10.5): messages sent past the member's last ack or command, signals
/// included, at most; more wait in the queue. Twice the client's 4, so a live member's ack
/// comes before its connection waits; a member that went away finds at most these ahead of
/// its next welcome, each a relay round trip before it.
pub const OWED_MAX: u32 = 8;
/// With `ack.prompt`: a message owed an ack this long stalls the member (§10.5), which then
/// catches up with `sync.resume`. The client acks within 2 s of an event frame; this leaves
/// the rest for two relay trips through a slow tunnel and a timer of a hidden page.
pub const ACK_OVERDUE_MS: u64 = 10_000;
/// With `push.hold` (§10.5 "Holding pushes"): a push less than this long after the previous
/// one finds the connection busy, and waits to go with what follows it.
pub const BUSY_GAP_MS: u64 = 1_000;
/// With `push.hold`: the first hold of a busy spell, ms; each further push in the spell holds
/// this much longer, up to [`HOLD_MAX_MS`].
pub const HOLD_MIN_MS: u64 = 200;
/// With `push.hold`: the longest a push is held, ms.
pub const HOLD_MAX_MS: u64 = 1_000;

/// One event waiting to be framed for a member.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Queued {
    /// The complete event envelope JSON, shared by every recipient of the same text.
    pub json: std::sync::Arc<str>,
    /// Its `member_seq`, for a member-stream event.
    pub member_seq: Option<u64>,
    /// Its channel and `channel_seq`, for a channel-stream event.
    pub channel: Option<(ChannelId, u64)>,
    /// Never held (`push.hold`, §10.5): voice, interactions and the end of a membership go
    /// at once, and take what waits ahead of them along.
    pub urgent: bool,
}

#[derive(Debug, Clone)]
struct InFlight {
    msgs: u32,
    member_seq: Option<u64>,
    channels: Vec<(ChannelId, u64)>,
    /// When it was sent.
    sent_ms: u64,
}

/// Per-connection flow-control state. Not persisted: after a restart every member is
/// stalled until its next `session.hello` (`schema.md`, `delivery_state`).
#[derive(Debug, Clone)]
pub struct Flow {
    window: u32,
    used: u32,
    entries: VecDeque<InFlight>,
    acked_member: u64,
    /// Acked channel cursors, kept only for channels in flight or queued: an id the member
    /// acks that is neither is ignored, so the map is bounded by what was sent.
    acked_channels: BTreeMap<ChannelId, u64>,
    /// The member cursor last written to `delivery_state`, and when.
    persisted: (u64, u64),
    /// No pushes while set (§10.5): from a stall until the next `sync.resume` or
    /// `session.hello`.
    pub stalled: bool,
    /// Pushes were left out since the member last caught up (a stall, or events while it
    /// was inactive): it is owed a `sync.resume_hint`.
    pub missed: bool,
    /// When the hint was last sent; not again within [`HINT_AGAIN_MS`] before the member
    /// catches up.
    hinted_ms: Option<u64>,
    /// Last command or ack.
    pub last_active_ms: u64,
    /// Last ack (or session start).
    pub last_ack_ms: u64,
    /// Events waiting for window space.
    pub queue: VecDeque<Queued>,
    /// What the connection views and the channels for its next digest (§10.5).
    pub digest: Digest,
    /// Signal-only messages sent since its last ack or command ([`SIGNALS_UNACKED_MAX`]).
    pub signals_unacked: u32,
    /// A lost frame was hinted ([`LOST_MS`]); not again until the member catches up.
    lost_hinted: bool,
    /// Typing lists that met backpressure, the newest per channel, sent once there is room
    /// (§10.5). Eviction: one per channel, replaced by a newer list; emptied with the session.
    pub typing_held: BTreeMap<ChannelId, String>,
    /// The welcome listed `ack.prompt`: [`OWED_MAX`] and [`ACK_OVERDUE_MS`] apply. Kept
    /// across [`Flow::start_session`] (a binding starts one after the hello said it).
    prompt: bool,
    /// The welcome listed `push.hold`: a busy connection's pushes wait a moment to go
    /// together ([`Flow::hold_until`]). Kept across [`Flow::start_session`].
    hold: bool,
    /// When the queued pushes go at the latest, while they are held.
    held_until: Option<u64>,
    /// When the last push frame went, and how many in a row went less than
    /// [`BUSY_GAP_MS`] after the one before.
    last_push: Option<(u64, u32)>,
    /// When the member's last command came: its own events leave with the answer.
    commanded_ms: Option<u64>,
}

impl Flow {
    /// A stalled flow with `window` messages (clamped by the caller to 32–64).
    #[must_use]
    pub fn new(window: u32) -> Self {
        Self {
            window,
            used: 0,
            entries: VecDeque::new(),
            acked_member: 0,
            acked_channels: BTreeMap::new(),
            persisted: (0, 0),
            stalled: true,
            missed: false,
            hinted_ms: None,
            last_active_ms: 0,
            last_ack_ms: 0,
            queue: VecDeque::new(),
            digest: Digest::default(),
            signals_unacked: 0,
            lost_hinted: false,
            typing_held: BTreeMap::new(),
            prompt: false,
            hold: false,
            held_until: None,
            last_push: None,
            commanded_ms: None,
        }
    }

    /// Whether the member acks promptly (`ack.prompt`), from its latest welcome.
    pub const fn set_prompt(&mut self, prompt: bool) {
        self.prompt = prompt;
    }

    /// Whether a busy connection's pushes may be held (`push.hold`), from its latest welcome.
    pub const fn set_hold(&mut self, hold: bool) {
        self.hold = hold;
    }

    /// A new session (`session.hello`): nothing in flight, not stalled, active. The cursor
    /// still to be written survives it.
    pub fn start_session(&mut self, now: u64) {
        let (window, acked, persisted) = (self.window, self.acked_member, self.persisted);
        let (prompt, hold, counts) = (self.prompt, self.hold, self.digest.counts);
        *self = Self::new(window);
        self.acked_member = acked;
        self.persisted = persisted;
        self.prompt = prompt;
        self.hold = hold;
        self.digest.counts = counts;
        self.stalled = false;
        self.last_active_ms = now;
        self.last_ack_ms = now;
    }

    /// A command arrived at `now`: the member is active and reads what it is sent.
    pub const fn commanded(&mut self, now: u64) {
        self.last_active_ms = now;
        self.signals_unacked = 0;
    }

    /// A command other than an ack arrived at `now`: what is held for the member goes with
    /// its answer (`push.hold`).
    pub const fn asked(&mut self, now: u64) {
        self.commanded_ms = Some(now);
    }

    /// With `push.hold` (§10.5 "Holding pushes"): until when the queued pushes wait at `now`,
    /// or `None` when they go now. `full`: what is queued already fills a transport message.
    ///
    /// They go at once when the connection is quiet (nothing pushed in the last
    /// [`BUSY_GAP_MS`]), when one of them is urgent, when they fill a message, and when the
    /// member just sent a command (its own events leave with the answer). Otherwise the first
    /// of them waits [`HOLD_MIN_MS`], longer the longer the connection stays busy, up to
    /// [`HOLD_MAX_MS`].
    pub fn hold_until(&mut self, now: u64, full: bool) -> Option<u64> {
        let go = !self.hold
            || self.queue.is_empty()
            || full
            || self.commanded_ms == Some(now)
            || self.queue.iter().any(|q| q.urgent);
        if go {
            self.held_until = None;
            return None;
        }
        let busy = self
            .last_push
            .filter(|(at, _)| now.saturating_sub(*at) < BUSY_GAP_MS);
        let until = match (self.held_until, busy) {
            (Some(until), _) => until,
            (None, None) => return None,
            (None, Some((_, streak))) => {
                let steps = u64::from(streak).saturating_add(1);
                let wait = HOLD_MIN_MS.saturating_mul(steps).min(HOLD_MAX_MS);
                *self.held_until.insert(now.saturating_add(wait))
            }
        };
        // Past its deadline the hold stays noted until the push goes ([`Flow::pushed`]), which
        // then carries the busy spell on.
        (until > now).then_some(until)
    }

    /// When held pushes are due to go, if later than `now`: a timer of the connection.
    #[must_use]
    pub fn held_until(&self, now: u64) -> Option<u64> {
        self.held_until.filter(|t| *t > now)
    }

    /// Whether pushes are being held (`push.hold`): a signal then rides with them instead
    /// of going alone or being dropped.
    #[must_use]
    pub const fn holding(&self) -> bool {
        self.held_until.is_some()
    }

    /// A push frame went at `now`: a busy spell goes on (it ends a hold, or came soon after
    /// the previous push), or a quiet connection starts one.
    pub fn pushed(&mut self, now: u64) {
        let held = self.held_until.is_some();
        let streak = match self.last_push {
            Some((at, n)) if held || now.saturating_sub(at) < BUSY_GAP_MS => n.saturating_add(1),
            _ => 0,
        };
        self.last_push = Some((now, streak));
        self.held_until = None;
    }

    /// Sends whatever is held at the next flush (a host shutting down).
    pub const fn release_held(&mut self) {
        self.hold = false;
        self.held_until = None;
    }

    /// Whether the member sent a command or ack within [`ACTIVE_MS`].
    #[must_use]
    pub const fn active(&self, now: u64) -> bool {
        now.saturating_sub(self.last_active_ms) <= ACTIVE_MS
    }

    /// Messages in flight.
    #[must_use]
    pub const fn used(&self) -> u32 {
        self.used
    }

    /// Whether a frame of `cost` messages fits in the remaining window and, for a prompt
    /// member, within [`OWED_MAX`] of its last ack or command (a larger frame goes alone).
    #[must_use]
    pub fn fits(&self, cost: u32) -> bool {
        let owed = self.owed();
        self.used.saturating_add(cost) <= self.window
            && (!self.prompt || owed == 0 || owed.saturating_add(cost) <= OWED_MAX)
    }

    /// Messages sent since the member's last ack or command: frames and signals.
    #[must_use]
    pub fn owed(&self) -> u32 {
        let frames: u32 = self
            .entries
            .iter()
            .filter(|f| f.sent_ms > self.last_active_ms)
            .map(|f| f.msgs)
            .sum();
        frames.saturating_add(self.signals_unacked)
    }

    /// Records a frame sent at `now`. A full window does not stall: what does not fit waits
    /// in the queue (§10.5), and a response always goes.
    pub fn record(
        &mut self,
        msgs: u32,
        member_seq: Option<u64>,
        channels: Vec<(ChannelId, u64)>,
        now: u64,
    ) {
        self.used = self.used.saturating_add(msgs);
        // A channel event the member already acked (it read past it with `sync.*` while the
        // event waited here) is covered from the start.
        let mut channels = channels;
        channels.retain(|(ch, s)| self.acked_channels.get(ch).is_none_or(|a| s > a));
        self.entries.push_back(InFlight {
            msgs,
            member_seq,
            channels,
            sent_ms: now,
        });
    }

    /// Stops pushing and drops queued events: the member catches up from its cursors with
    /// `sync.resume` (§10.5), which it is told to do the next time it speaks
    /// ([`Flow::owes_hint`]).
    pub fn stall(&mut self) {
        self.stalled = true;
        self.missed = true;
        self.queue.clear();
        self.held_until = None;
    }

    /// Whether the member is owed a `sync.resume_hint` at `now`; marks it sent.
    pub fn owes_hint(&mut self, now: u64) -> bool {
        let owed = self.missed
            && self
                .hinted_ms
                .is_none_or(|t| now.saturating_sub(t) >= HINT_AGAIN_MS);
        if owed {
            self.hinted_ms = Some(now);
        }
        owed
    }

    /// Applies `sync.ack` cursors (only forward) and frees covered messages. An ack does not
    /// lift a stall: what was left out meanwhile is only caught up by `sync.resume`.
    pub fn ack(&mut self, member: u64, channels: &[(ChannelId, u64)], now: u64) {
        self.acked_member = self.acked_member.max(member);
        let carried = self.carried();
        for (ch, seq) in channels {
            if self.acked_channels.contains_key(ch) || carried.contains(ch) {
                let e = self.acked_channels.entry(*ch).or_insert(0);
                *e = (*e).max(*seq);
            }
        }
        let (am, ac) = (self.acked_member, &self.acked_channels);
        let covered = |f: &InFlight| {
            f.member_seq.is_none_or(|s| s <= am)
                && f.channels
                    .iter()
                    .all(|(ch, s)| ac.get(ch).is_some_and(|a| s <= a))
        };
        let mut freed = 0;
        self.entries.retain(|f| {
            let done = covered(f);
            if done {
                freed += f.msgs;
            }
            !done
        });
        self.used = self.used.saturating_sub(freed);
        self.last_ack_ms = now;
        self.last_active_ms = now;
        self.signals_unacked = 0;
        self.note_lost(now);
        let carried = self.carried();
        self.acked_channels.retain(|ch, _| carried.contains(ch));
    }

    /// Owes a `sync.resume_hint` at once when the oldest frame still in flight went more
    /// than [`LOST_MS`] before `now`: the ack that just came should have covered it. Once
    /// per episode, which ends when the member catches up ([`Flow::resync`]).
    fn note_lost(&mut self, now: u64) {
        let lost = self
            .entries
            .front()
            .is_some_and(|f| now.saturating_sub(f.sent_ms) > LOST_MS);
        if lost && !self.lost_hinted {
            self.lost_hinted = true;
            self.missed = true;
            self.hinted_ms = None;
        }
    }

    /// The channels with an event in flight or queued: one pass over both, whatever the
    /// number of channels acked.
    fn carried(&self) -> BTreeSet<ChannelId> {
        let in_flight = self
            .entries
            .iter()
            .flat_map(|f| f.channels.iter().map(|c| c.0));
        let queued = self.queue.iter().filter_map(|q| q.channel.map(|c| c.0));
        in_flight.chain(queued).collect()
    }

    /// The acknowledged member cursor, if it moved past what was written and the last write
    /// is [`PERSIST_ACK_MS`] old (or `now` is the close: `force`). Marks it written.
    pub fn ack_to_persist(&mut self, now: u64, force: bool) -> Option<u64> {
        let (written, at) = self.persisted;
        let due = force || now.saturating_sub(at) >= PERSIST_ACK_MS;
        (self.acked_member > written && due).then(|| {
            self.persisted = (self.acked_member, now);
            self.acked_member
        })
    }

    /// When the acknowledged member cursor is next due to be written while the connection
    /// lasts ([`Flow::ack_to_persist`]): `None` when nothing new was acked.
    #[must_use]
    pub const fn persist_due(&self) -> Option<u64> {
        let (written, at) = self.persisted;
        if self.acked_member > written {
            Some(at.saturating_add(PERSIST_ACK_MS))
        } else {
            None
        }
    }

    /// `sync.resume`: the member re-read its streams from its cursors, so nothing sent before
    /// is outstanding; the window is emptied and a stall lifted.
    pub fn resync(&mut self, now: u64) {
        self.entries.clear();
        self.used = 0;
        self.stalled = false;
        self.missed = false;
        self.hinted_ms = None;
        self.lost_hinted = false;
        self.last_ack_ms = now;
        self.last_active_ms = now;
    }

    /// Whether frames have been in flight without an ack for [`STALL_MS`]: since the oldest
    /// still in flight was sent, or since the last ack if that came later. A member whose
    /// last ack is old is not stalled by the next frame it is sent.
    #[must_use]
    pub fn stall_due(&self, now: u64) -> bool {
        self.stall_deadline().is_some_and(|at| now >= at)
    }

    /// When the first message still in flight that was sent after the member's last command
    /// or ack went out: from then on the member owes an ack, which a client sends within 15 s
    /// of receiving any frame (§10.5). `None` when nothing was sent since it last spoke.
    #[must_use]
    pub fn owed_since(&self) -> Option<u64> {
        self.entries
            .iter()
            .map(|f| f.sent_ms)
            .find(|sent| *sent > self.last_active_ms)
    }

    /// When [`Flow::stall_due`] becomes true, if frames are in flight: [`STALL_MS`] without
    /// an ack, or for a prompt member, [`ACK_OVERDUE_MS`] after the first message it owes an
    /// ack for.
    #[must_use]
    pub fn stall_deadline(&self) -> Option<u64> {
        let oldest = self.entries.front().map(|f| f.sent_ms)?;
        let overdue = self
            .owed_since()
            .filter(|_| self.prompt)
            .map(|t| t.saturating_add(ACK_OVERDUE_MS));
        let stall = oldest.max(self.last_ack_ms).saturating_add(STALL_MS);
        (!self.stalled && self.used > 0).then(|| overdue.map_or(stall, |o| o.min(stall)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn queued(urgent: bool) -> Queued {
        Queued {
            json: "{}".into(),
            member_seq: None,
            channel: None,
            urgent,
        }
    }

    fn holding_flow() -> Flow {
        let mut f = Flow::new(48);
        f.start_session(0);
        f.set_hold(true);
        f.pushed(1_000);
        f
    }

    #[test]
    fn a_push_soon_after_another_waits_and_an_urgent_one_takes_it_along() {
        let mut f = holding_flow();
        f.queue.push_back(queued(false));
        assert_eq!(f.hold_until(1_100, false), Some(1_100 + HOLD_MIN_MS));
        assert!(f.holding());
        // Asking again keeps the first deadline.
        assert_eq!(f.hold_until(1_200, false), Some(1_100 + HOLD_MIN_MS));
        f.queue.push_back(queued(true));
        assert_eq!(f.hold_until(1_200, false), None, "urgent: everything goes");
        assert!(!f.holding());
    }

    #[test]
    fn a_full_message_or_the_member_s_own_command_goes_at_once() {
        let mut f = holding_flow();
        f.queue.push_back(queued(false));
        assert_eq!(f.hold_until(1_100, true), None, "fills a message");
        f.asked(1_150);
        assert_eq!(f.hold_until(1_150, false), None, "with the answer");
        // An ack is no command whose answer could take them.
        f.commanded(1_160);
        assert!(f.hold_until(1_160, false).is_some());
    }

    #[test]
    fn a_quiet_connection_or_one_without_the_capability_never_waits() {
        let mut f = holding_flow();
        f.queue.push_back(queued(false));
        assert_eq!(f.hold_until(1_000 + BUSY_GAP_MS, false), None, "quiet");
        let mut plain = Flow::new(48);
        plain.start_session(0);
        plain.pushed(1_000);
        plain.queue.push_back(queued(false));
        assert_eq!(plain.hold_until(1_100, false), None);
    }

    #[test]
    fn the_hold_grows_through_a_busy_spell_up_to_its_cap_and_survives_a_new_session() {
        let mut f = holding_flow();
        let mut now = 1_000;
        let mut waits = Vec::new();
        for _ in 0..8 {
            now += 100;
            f.queue.push_back(queued(false));
            let until = f.hold_until(now, false).unwrap();
            waits.push(until - now);
            f.queue.clear();
            now = until;
            f.pushed(now);
        }
        assert_eq!(waits, [200, 400, 600, 800, 1_000, 1_000, 1_000, 1_000]);
        f.start_session(now);
        f.pushed(now);
        f.queue.push_back(queued(false));
        assert_eq!(f.hold_until(now + 10, false), Some(now + 10 + HOLD_MIN_MS));
    }
}
