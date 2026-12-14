//! [`CursorTable`]: the stream cursors of one community, and their held events.

use std::collections::{BTreeMap, BTreeSet};

use super::{Cursor, Held, Viewing};
use crate::command::object::Cursors;
use crate::envelope::MAX_JSON_INTEGER;
use crate::ids::ChannelId;

/// Most events held aside per stream; later ones are dropped (the repair fetches them).
const MAX_HELD: usize = 1_024;

/// Which stream.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::client) enum Key {
    Member,
    Channel(ChannelId),
}

/// The result of offering one sequenced event.
#[derive(Debug)]
pub(in crate::client) enum Offer {
    /// `sequence ≤ cursor`: drop it.
    Duplicate,
    /// Apply these, in order (the event and any held ones it made contiguous).
    Ready(Vec<Held>),
    /// `sequence > cursor + 1`: held aside; `expected` is the missing sequence.
    Gap { expected: u64 },
}

/// The member cursor and one cursor per channel (§10).
///
/// SPEC: §10 does not say where a channel's cursor starts when the client has none (a new
/// channel, or one it never listed). It starts at 0, so a first event above 1 is a gap and
/// `sync.resume` reports the channel's floor (§10.6), which then raises the cursor.
#[derive(Debug, Clone, Default)]
pub struct CursorTable {
    pub(super) member: Cursor,
    pub(super) channels: BTreeMap<ChannelId, Cursor>,
    pub(super) dirty: BTreeSet<ChannelId>,
    /// Heads the host reported above the cursors (`channel.activity`, §10.5).
    pub(super) remote: BTreeMap<ChannelId, u64>,
    /// Posts and mentions the host counted above the cursors (`activity.counts`, §10.5).
    /// Eviction: as `remote`; a count restarts once the cursor reached the head it was for.
    pub(super) posts: BTreeMap<ChannelId, (u64, u64)>,
    /// What the client last said it views.
    pub(super) viewing: Viewing,
}

impl CursorTable {
    /// The member-stream cursor.
    #[must_use]
    pub const fn member(&self) -> u64 {
        self.member.applied
    }

    /// A channel's cursor, if tracked.
    #[must_use]
    pub fn channel(&self, id: &ChannelId) -> Option<u64> {
        self.channels.get(id).map(Cursor::applied)
    }

    /// Sets the member cursor exactly (after a snapshot, §10.1), dropping held events.
    pub fn set_member(&mut self, seq: u64) {
        self.member = Cursor {
            applied: seq,
            held: BTreeMap::new(),
        };
    }

    /// Sets a channel cursor exactly (after paging history), dropping held events.
    pub fn set_channel(&mut self, id: ChannelId, seq: u64) {
        let cursor = Cursor {
            applied: seq,
            held: BTreeMap::new(),
        };
        self.channels.insert(id, cursor);
        self.dirty.insert(id);
    }

    /// Stops tracking a channel (lost access, `sync.resume.hidden`).
    pub fn remove_channel(&mut self, id: &ChannelId) {
        self.channels.remove(id);
        self.dirty.remove(id);
        self.remote.remove(id);
        self.posts.remove(id);
    }

    /// Raises cursors to the given ones (binding responses); never lowers them.
    pub fn seed(&mut self, cursors: &Cursors) {
        self.raise(Key::Member, cursors.member);
        for c in &cursors.channels {
            self.raise(Key::Channel(c.channel_id), c.seq);
        }
    }

    fn cursor(&mut self, key: Key) -> &mut Cursor {
        match key {
            Key::Member => &mut self.member,
            Key::Channel(id) => self.channels.entry(id).or_default(),
        }
    }

    pub(in crate::client) fn offer(&mut self, key: Key, seq: u64, held: Held) -> Offer {
        if let Key::Channel(id) = key {
            self.dirty.insert(id);
        }
        let cursor = self.cursor(key);
        if seq <= cursor.applied {
            return Offer::Duplicate;
        }
        if seq > cursor.applied.saturating_add(1) {
            if cursor.held.len() < MAX_HELD {
                cursor.held.entry(seq).or_insert(held);
            }
            return Offer::Gap {
                expected: cursor.applied.saturating_add(1),
            };
        }
        cursor.applied = seq;
        let mut ready = vec![held];
        ready.extend(cursor.release());
        Offer::Ready(ready)
    }

    /// Raises a cursor to `floor` (§10.6) and releases what became contiguous.
    /// Host-supplied values are clamped to `2^53 − 1` (§2), so nothing overflows.
    pub(in crate::client) fn raise(&mut self, key: Key, floor: u64) -> Vec<Held> {
        let floor = floor.min(MAX_JSON_INTEGER);
        let cursor = self.cursor(key);
        cursor.applied = cursor.applied.max(floor);
        cursor.release()
    }

    /// Accepts a gap the host cannot fill (§10.2: no `READ_MESSAGE_HISTORY`): jumps to the
    /// first held event and releases from there.
    pub(in crate::client) fn skip_gap(&mut self, key: Key) -> Vec<Held> {
        let cursor = self.cursor(key);
        match cursor.held.keys().next() {
            Some(first) => {
                cursor.applied = first - 1;
                cursor.release()
            }
            None => Vec::new(),
        }
    }

    /// Every stream with events held behind a gap.
    pub(in crate::client) fn gap_keys(&self) -> Vec<Key> {
        let member = (!self.member.held.is_empty()).then_some(Key::Member);
        let channels = self
            .channels
            .iter()
            .filter(|(_, c)| !c.held.is_empty())
            .map(|(id, _)| Key::Channel(*id));
        member.into_iter().chain(channels).collect()
    }

    pub(in crate::client) fn drop_held(&mut self, key: Key) {
        self.cursor(key).held.clear();
    }
}
