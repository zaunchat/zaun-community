//! Tiered push for one connection (specification §10.5): the channel it views, and the
//! channels whose events it was not sent, for its next `channel.activity` digest, with how
//! many of them were posts and mentions of the member for a client that counts
//! (`activity.counts`).
//!
//! A channel-stream event goes in full to a connection that views its channel or never said
//! what it views (and to bots, the members it mentions, DM participants and members who
//! cannot read history; the distributor decides). Every other recipient only has the
//! channel marked here; a digest of the marked channels and their heads goes out at most
//! every [`digest_ms`]. A digest is a hint: unread state comes from the cursors, so a lost
//! one loses nothing.

use std::collections::BTreeMap;

use zaun_community_protocol::ids::ChannelId;

/// The shortest interval between two digests to one connection, ms.
pub const DIGEST_MIN_MS: u64 = 2_000;
/// The longest, ms.
pub const DIGEST_MAX_MS: u64 = 10_000;
/// Added per active member of the community, ms.
pub const DIGEST_PER_MEMBER_MS: u64 = 20;

/// `DIGEST_MS` for a community with `active` active members:
/// `clamp(2 000 + 20 · active, 2 000, 10 000)` ms.
#[must_use]
pub fn digest_ms(active: usize) -> u64 {
    let active = u64::try_from(active).unwrap_or(u64::MAX);
    DIGEST_MIN_MS
        .saturating_add(DIGEST_PER_MEMBER_MS.saturating_mul(active))
        .clamp(DIGEST_MIN_MS, DIGEST_MAX_MS)
}

/// What a connection said it views (`signal.presence { viewing }`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Viewing {
    /// Never said since its `session.hello`: every channel's events go in full.
    #[default]
    Unknown,
    /// No channel.
    None,
    /// This channel.
    Channel(ChannelId),
}

/// What one digest says of one channel.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct Marked {
    /// The latest `channel_seq` not sent.
    pub head: u64,
    /// Posts (`message.created` by another member) among the events not sent.
    pub posts: u32,
    /// Those of them that mention the member (and were pushed in full).
    pub mentions: u32,
}

/// How one event not sent counts in the digest.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Mark {
    /// A post by another member.
    pub post: bool,
    /// A post that mentions the member.
    pub mention: bool,
}

/// One connection's digest state. Rebuilt with its flow at every `session.hello`.
#[derive(Debug, Clone, Default)]
pub struct Digest {
    /// What the connection views.
    pub viewing: Viewing,
    /// The welcome listed `activity.counts`: digests carry `messages` and `mentions`.
    pub counts: bool,
    /// Channels with events not sent, their heads and counts. Eviction: emptied by each
    /// digest sent; bounded meanwhile by the channels of one community.
    dirty: BTreeMap<ChannelId, Marked>,
    /// When the first channel was marked since the last digest.
    since_ms: Option<u64>,
    /// When the last digest went.
    sent_ms: Option<u64>,
}

impl Digest {
    /// Whether channel `ch`'s events go to this connection in full.
    #[must_use]
    pub fn wants(&self, ch: ChannelId) -> bool {
        match self.viewing {
            Viewing::Unknown => true,
            Viewing::None => false,
            Viewing::Channel(v) => v == ch,
        }
    }

    /// Notes that event `seq` of `ch` was not sent at `now`, counted as `mark` says.
    pub fn mark(&mut self, ch: ChannelId, seq: u64, mark: Mark, now: u64) {
        let m = self.dirty.entry(ch).or_default();
        m.head = m.head.max(seq);
        m.posts = m.posts.saturating_add(u32::from(mark.post));
        m.mentions = m
            .mentions
            .saturating_add(u32::from(mark.post && mark.mention));
        self.since_ms.get_or_insert(now);
    }

    /// Records what the connection views at `now`. A newly viewed channel that was marked
    /// makes the digest due at once, so the client learns how far behind it is and fetches.
    pub fn set_viewing(&mut self, viewing: Viewing, now: u64) {
        self.viewing = viewing;
        if let Viewing::Channel(ch) = viewing
            && self.dirty.contains_key(&ch)
        {
            self.sent_ms = None;
            self.since_ms = Some(now);
        }
    }

    /// When the next digest is due with `interval` ms between digests: the first mark
    /// after a quiet interval goes at once, later ones wait out the interval.
    #[must_use]
    pub fn due(&self, interval: u64) -> Option<u64> {
        let since = self.since_ms?;
        Some(since.max(self.sent_ms.map_or(0, |s| s.saturating_add(interval))))
    }

    /// Takes the marked channels with their heads and counts, sorted by id, as sent at `now`.
    pub fn take(&mut self, now: u64) -> Vec<(ChannelId, Marked)> {
        self.since_ms = None;
        self.sent_ms = Some(now);
        std::mem::take(&mut self.dirty).into_iter().collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ch(n: u8) -> ChannelId {
        ChannelId::from_bytes([n; 16])
    }

    #[test]
    fn digest_interval_scales_with_active_members_within_bounds() {
        assert_eq!(digest_ms(0), 2_000);
        assert_eq!(digest_ms(100), 4_000);
        assert_eq!(digest_ms(400), 10_000);
        assert_eq!(digest_ms(1_000_000), 10_000);
    }

    #[test]
    fn one_digest_per_interval_with_the_latest_heads_sorted() {
        let mut d = Digest {
            viewing: Viewing::None,
            ..Digest::default()
        };
        assert!(!d.wants(ch(1)));
        assert_eq!(d.due(5_000), None);
        let post = Mark {
            post: true,
            mention: false,
        };
        d.mark(ch(2), 7, post, 100);
        d.mark(ch(1), 3, Mark::default(), 150);
        d.mark(
            ch(2),
            9,
            Mark {
                post: true,
                mention: true,
            },
            200,
        );
        assert_eq!(
            d.due(5_000),
            Some(100),
            "the first after a quiet interval at once"
        );
        let marked = |head, posts, mentions| Marked {
            head,
            posts,
            mentions,
        };
        assert_eq!(
            d.take(100),
            [(ch(1), marked(3, 0, 0)), (ch(2), marked(9, 2, 1))]
        );
        d.mark(ch(1), 4, post, 1_000);
        assert_eq!(d.due(5_000), Some(5_100));
        // Viewing a marked channel sends the digest at once.
        d.set_viewing(Viewing::Channel(ch(1)), 2_000);
        assert!(d.wants(ch(1)) && !d.wants(ch(2)));
        assert_eq!(d.due(5_000), Some(2_000));
        assert!(
            Digest::default().wants(ch(3)),
            "unknown viewing gets everything"
        );
    }
}
