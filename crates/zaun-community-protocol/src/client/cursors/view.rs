//! Tiered push on the client side (§10.5): the channel the client told the host it views,
//! and the heads the host reported for channels whose events it did not send.
//!
//! A host sends a channel's events in full only to a connection viewing it (or one that
//! never said what it views); the others get `channel.activity` digests with the channel's
//! head. Unread state is `remote_head − cursor`. A channel whose head is ahead of the cursor
//! is fetched with `sync.events` once viewed, not before: a skip ahead in a channel not
//! viewed is not a gap to repair.

use super::CursorTable;
use crate::ids::ChannelId;

/// What this client last told the host it views.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Viewing {
    /// Never said: the host sends every channel's events in full.
    #[default]
    Unknown,
    /// No channel.
    None,
    /// This channel.
    Channel(ChannelId),
}

impl Viewing {
    /// The viewing a `signal.presence { viewing }` sets.
    #[must_use]
    pub const fn of(channel: Option<ChannelId>) -> Self {
        match channel {
            Some(id) => Self::Channel(id),
            None => Self::None,
        }
    }
}

impl CursorTable {
    /// What the client last said it views.
    #[must_use]
    pub const fn viewing(&self) -> Viewing {
        self.viewing
    }

    /// The latest head known for channel `id`: the highest the host reported (digest or a
    /// pushed event), or the cursor when that is higher.
    #[must_use]
    pub fn remote_head(&self, id: &ChannelId) -> u64 {
        let applied = self.channel(id).unwrap_or(0);
        self.remote.get(id).copied().unwrap_or(0).max(applied)
    }

    /// Events of channel `id` above the cursor that the host reported (unread).
    #[must_use]
    pub fn unread(&self, id: &ChannelId) -> u64 {
        self.remote_head(id) - self.channel(id).unwrap_or(0)
    }

    /// Posts (`message.created` by other members) of channel `id` above the cursor, as the
    /// host counted them in its digests (`activity.counts`, §10.5); 0 once the cursor
    /// reached the reported head, or from a host that does not count. A hint: a lost digest
    /// loses its count, and an early mention the client was also sent is in it.
    #[must_use]
    pub fn unread_posts(&self, id: &ChannelId) -> u64 {
        self.counted(id).0
    }

    /// Of [`CursorTable::unread_posts`], those that mention the member.
    #[must_use]
    pub fn unread_mentions(&self, id: &ChannelId) -> u64 {
        self.counted(id).1
    }

    fn counted(&self, id: &ChannelId) -> (u64, u64) {
        if self.behind(id) {
            self.posts.get(id).copied().unwrap_or_default()
        } else {
            (0, 0)
        }
    }

    /// Adds a digest's counts for `id` (its posts and mentions since the previous digest),
    /// before its head is noted: a channel already read up to its known head starts over.
    pub(in crate::client) fn note_counts(&mut self, id: ChannelId, posts: u32, mentions: u32) {
        let read = !self.behind(&id);
        let entry = self.posts.entry(id).or_default();
        if read {
            *entry = (0, 0);
        }
        entry.0 = entry.0.saturating_add(u64::from(posts));
        entry.1 = entry.1.saturating_add(u64::from(mentions));
    }

    /// Records what the client now views.
    pub(in crate::client) const fn set_viewing(&mut self, viewing: Viewing) {
        self.viewing = viewing;
    }

    /// Raises the known head of `id` to `head`. Bounded by the channels the host reports;
    /// an entry leaves with its channel ([`CursorTable::remove_channel`]).
    pub(in crate::client) fn note_head(&mut self, id: ChannelId, head: u64) {
        let known = self.remote.entry(id).or_insert(0);
        *known = (*known).max(head);
    }

    /// Whether the client said it views a channel other than `id` (or none): the host then
    /// sends `id`'s events only when they mention the member.
    pub(in crate::client) fn in_background(&self, id: ChannelId) -> bool {
        match self.viewing {
            Viewing::Unknown => false,
            Viewing::None => true,
            Viewing::Channel(v) => v != id,
        }
    }

    /// Whether the host reported events of `id` above the cursor.
    pub(in crate::client) fn behind(&self, id: &ChannelId) -> bool {
        self.remote_head(id) > self.channel(id).unwrap_or(0)
    }
}
