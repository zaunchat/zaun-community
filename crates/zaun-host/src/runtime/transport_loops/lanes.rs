//! [`Lanes`]: each connection's frames held while its last SimpleX message is not yet with the
//! relay, so a busy connection gets its frames in a few full messages instead of one message
//! per frame.
//!
//! `simplex-client` sends a connection's messages one at a time: each waits for the relay's
//! answer to the one before (a round trip, two when the relay delays small answers), and the
//! member's client takes them one at a time too (an ACK each). A message per frame therefore
//! caps a connection at about one frame per round trip: a channel busier than that falls
//! further behind with every post. Holding the frames that come while a message is on its way
//! and sending them together when it arrives costs no wait (they would queue behind it in the
//! client anyway) and packs them into as few messages as fit.
//!
//! A connection with nothing on its way sends at once. What is held goes when the relay takes
//! the message on its way, when the client says the send failed, before the connection is
//! closed, when it outgrows [`HELD_MAX`], or after [`HOLD_TICKS`] ticks without an answer (a
//! relay that is down: the client's own queue then keeps it, as before).

use std::collections::HashMap;

/// Ticks (one a second) a connection's frames are held for without an answer to the message
/// on its way; then they are handed to the client, which queues them.
pub(super) const HOLD_TICKS: u64 = 3;

/// Bytes held for one connection past which they are handed to the client at once.
pub(super) const HELD_MAX: usize = 256 * 1024;

/// Bytes held for all connections together past which nothing more is held: a host with
/// many slow members queues in the client, as before, rather than in memory here.
pub(super) const HELD_TOTAL_MAX: usize = 32 * 1024 * 1024;

#[derive(Debug)]
struct Busy {
    handle: u64,
    since: u64,
}

/// The holding state of every connection with a message on its way.
#[derive(Debug, Default)]
pub(super) struct Lanes {
    /// Whether the port reports when the relay takes a message ([`Port::reports_sent`]);
    /// without it nothing is ever held.
    ///
    /// [`Port::reports_sent`]: crate::transport::Port::reports_sent
    on: bool,
    /// Eviction: the answer to the message, its failure, [`Self::tick`] or [`Self::close`].
    busy: HashMap<i64, Busy>,
    /// Which connection each message on its way belongs to. Eviction: as `busy`.
    handles: HashMap<u64, i64>,
    /// Frames waiting for a connection's message on its way, in order, and their bytes.
    /// Eviction: sent with the next message, or at [`Self::close`].
    held: HashMap<i64, (Vec<String>, usize)>,
    /// Bytes in `held`, all connections together.
    total: usize,
    /// Ticks so far.
    ticks: u64,
}

impl Lanes {
    pub(super) fn new(on: bool) -> Self {
        Self {
            on,
            ..Self::default()
        }
    }

    /// `texts` for `friend`: what goes now, or nothing while its message is on its way (they
    /// are held and go with the next).
    pub(super) fn offer(&mut self, friend: i64, texts: Vec<String>) -> Option<Vec<String>> {
        let size: usize = texts.iter().map(String::len).sum();
        if !self.on || !self.busy.contains_key(&friend) || self.total + size > HELD_TOTAL_MAX {
            // Whatever was held goes first, in order.
            return Some(match self.take(friend) {
                Some(mut held) => {
                    held.extend(texts);
                    held
                }
                None => texts,
            });
        }
        let (held, bytes) = self.held.entry(friend).or_default();
        *bytes += size;
        self.total += size;
        held.extend(texts);
        if *bytes > HELD_MAX {
            return self.take(friend);
        }
        None
    }

    /// `friend`'s held texts, out of `held`.
    fn take(&mut self, friend: i64) -> Option<Vec<String>> {
        let (texts, bytes) = self.held.remove(&friend)?;
        self.total -= bytes;
        Some(texts)
    }

    /// `friend`'s texts went out as send `handle`.
    pub(super) fn sent(&mut self, friend: i64, handle: u64) {
        if !self.on {
            return;
        }
        if let Some(old) = self.busy.insert(
            friend,
            Busy {
                handle,
                since: self.ticks,
            },
        ) {
            self.handles.remove(&old.handle);
        }
        self.handles.insert(handle, friend);
    }

    /// The relay took (or the client gave up on) a message of send `handle`: its connection's
    /// held texts, which go now.
    pub(super) fn done(&mut self, handle: u64) -> Option<(i64, Vec<String>)> {
        let friend = self.handles.remove(&handle)?;
        self.busy.remove(&friend);
        self.take(friend).map(|texts| (friend, texts))
    }

    /// One tick: the texts of connections whose message has been on its way too long.
    pub(super) fn tick(&mut self) -> Vec<(i64, Vec<String>)> {
        self.ticks += 1;
        let now = self.ticks;
        let stale: Vec<u64> = self
            .busy
            .values()
            .filter(|b| now.saturating_sub(b.since) >= HOLD_TICKS)
            .map(|b| b.handle)
            .collect();
        stale.into_iter().filter_map(|h| self.done(h)).collect()
    }

    /// `friend` is being closed: its held texts, which go before the close.
    pub(super) fn close(&mut self, friend: i64) -> Option<Vec<String>> {
        if let Some(b) = self.busy.remove(&friend) {
            self.handles.remove(&b.handle);
        }
        self.take(friend)
    }

    /// Connections with a message on its way.
    #[cfg(test)]
    pub(super) fn busy(&self) -> usize {
        self.busy.len()
    }

    /// Bytes held, all connections together.
    #[cfg(test)]
    pub(super) fn total(&self) -> usize {
        self.total
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn t(s: &str) -> Vec<String> {
        vec![s.to_owned()]
    }

    #[test]
    fn a_connection_with_nothing_on_its_way_sends_at_once() {
        let mut l = Lanes::new(true);
        assert_eq!(l.offer(1, t("a")), Some(t("a")));
        l.sent(1, 10);
        // Another connection is independent.
        assert_eq!(l.offer(2, t("x")), Some(t("x")));
    }

    #[test]
    fn frames_wait_for_the_message_on_its_way_and_go_together_in_order() {
        let mut l = Lanes::new(true);
        assert_eq!(l.offer(1, t("a")), Some(t("a")));
        l.sent(1, 10);
        assert_eq!(l.offer(1, t("b")), None);
        assert_eq!(l.offer(1, vec!["c".into(), "d".into()]), None);
        assert_eq!(l.done(99), None, "another send's answer frees nothing");
        assert_eq!(
            l.done(10),
            Some((1, vec!["b".into(), "c".into(), "d".into()]))
        );
        assert_eq!(l.busy(), 0);
        // A second answer to the same send (a batch of several messages) is ignored.
        assert_eq!(l.done(10), None);
        assert_eq!(l.offer(1, t("e")), Some(t("e")));
    }

    #[test]
    fn an_answer_with_nothing_held_frees_the_connection() {
        let mut l = Lanes::new(true);
        l.sent(1, 10);
        assert_eq!(l.done(10), None);
        assert_eq!(l.offer(1, t("a")), Some(t("a")));
    }

    #[test]
    fn without_answers_from_the_port_nothing_is_held() {
        let mut l = Lanes::new(false);
        l.sent(1, 10);
        assert_eq!(l.offer(1, t("a")), Some(t("a")));
        assert_eq!(l.busy(), 0);
    }

    #[test]
    fn held_frames_go_after_a_few_ticks_without_an_answer() {
        let mut l = Lanes::new(true);
        l.sent(1, 10);
        assert_eq!(l.offer(1, t("a")), None);
        for _ in 1..HOLD_TICKS {
            assert!(l.tick().is_empty());
        }
        assert_eq!(l.tick(), vec![(1, t("a"))]);
        assert_eq!(l.offer(1, t("b")), Some(t("b")));
    }

    #[test]
    fn too_much_held_goes_at_once() {
        let mut l = Lanes::new(true);
        l.sent(1, 10);
        let big = "x".repeat(HELD_MAX / 2 + 1);
        assert_eq!(l.offer(1, vec![big.clone()]), None);
        assert_eq!(l.offer(1, vec![big.clone()]), Some(vec![big.clone(), big]));
    }

    #[test]
    fn past_the_total_nothing_more_is_held() {
        let mut l = Lanes::new(true);
        let chunk = "x".repeat(HELD_MAX - 1);
        let mut friend = 0;
        while l.total() + chunk.len() <= HELD_TOTAL_MAX {
            friend += 1;
            l.sent(friend, friend as u64);
            assert_eq!(l.offer(friend, vec![chunk.clone()]), None);
        }
        // Every connection is busy, but a text past the total goes at once, behind what its
        // own connection held.
        let over = "a".repeat(HELD_TOTAL_MAX - l.total() + 1);
        assert_eq!(
            l.offer(1, vec![over.clone()]),
            Some(vec![chunk.clone(), over.clone()])
        );
        friend += 1;
        l.sent(friend, friend as u64);
        let over = "b".repeat(HELD_TOTAL_MAX - l.total() + 1);
        assert_eq!(l.offer(friend, vec![over.clone()]), Some(vec![over]));
        assert_eq!(l.done(2), Some((2, vec![chunk])));
    }

    #[test]
    fn a_closing_connection_hands_back_what_it_held() {
        let mut l = Lanes::new(true);
        l.sent(1, 10);
        assert_eq!(l.offer(1, t("a")), None);
        assert_eq!(l.close(1), Some(t("a")));
        assert_eq!(l.done(10), None);
        assert_eq!(l.close(1), None);
    }
}
