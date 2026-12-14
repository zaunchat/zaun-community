//! Tiered push (specification §10.5): who gets a channel event in full, who only a
//! `channel.activity` digest, and sending the digests.
//!
//! In full: bots (hosted or external), connections that never said what they view or view
//! the event's channel, members the event mentions (by id, by a role they hold, or
//! `@everyone`), both participants of a DM, and members without `READ_MESSAGE_HISTORY`
//! there (they could not fetch it later). Everyone else gets the channel marked for the
//! next digest. Member-stream, voice and signal events never come here.

use std::collections::HashMap;
use std::sync::Arc;

use serde::Deserialize;
use zaun_community_protocol::bits::Permissions;
use zaun_community_protocol::command::object::Mentions;
use zaun_community_protocol::event::{ActivityEntry, ChannelActivity, Event};
use zaun_community_protocol::ids::{ChannelId, CommunityId, MemberId};
use zaun_community_protocol::permissions::Resolved;

use crate::Engine;
use crate::conn::{DIGEST_MIN_MS, Mark, Marked, QUEUE_MAX, Queued, digest_ms};
use crate::service::{Actor, ChannelView, event_envelope};

/// A digest's channels with their heads and counts, sorted by channel id, and whether the
/// recipient takes the counts (`activity.counts`).
type Heads = (Vec<(ChannelId, Marked)>, bool);

/// How a channel event reaches one recipient.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Push {
    /// In full whatever it views, covered by its channel cursor.
    Full,
    /// In full because it mentions the recipient. One that does not view the channel may
    /// be behind there, so its ack need not cover the event (it fetches the channel when it
    /// views it): the frame is held in the window like a live event.
    Mention,
    /// In full when it views the channel; otherwise only marked for the digest.
    Viewers,
}

/// The mentions and author of a stored `message.created` or `message.updated` envelope.
#[derive(Deserialize)]
struct Stored {
    body: StoredBody,
}

#[derive(Deserialize)]
struct StoredBody {
    #[serde(default)]
    mentions: Option<Mentions>,
    #[serde(default)]
    author_id: Option<MemberId>,
}

/// What tiering needs of one channel event: whom it mentions, and who posted it when it is a
/// new message (a post, counted in digests).
#[derive(Debug, Default)]
pub(super) struct Facts {
    /// The mentions of a message event with any.
    pub(super) mentions: Option<Mentions>,
    /// The author of a `message.created`.
    pub(super) author: Option<MemberId>,
}

/// The [`Facts`] of an event's payload.
pub(super) fn facts_of(payload: &str) -> Facts {
    let created = payload.contains(r#""type":"message.created""#);
    let message = created || payload.contains(r#""type":"message.updated""#);
    if !message {
        return Facts::default();
    }
    let Ok(stored) = serde_json::from_str::<Stored>(payload) else {
        return Facts::default();
    };
    Facts {
        mentions: stored.body.mentions,
        author: stored.body.author_id.filter(|_| created),
    }
}

/// How `actor`, with `perms` in the channel of `view`, gets an event of it that carries
/// `mentions`.
pub(super) fn push_for(
    actor: &Actor,
    view: &ChannelView,
    perms: &Resolved,
    mentions: Option<&Mentions>,
) -> Push {
    let reads = perms.has(Permissions::READ_MESSAGE_HISTORY);
    if actor.member.bot_id.is_some() || view.dm.is_some() || !reads {
        return Push::Full;
    }
    let mentioned = mentions.is_some_and(|m| {
        m.everyone
            || m.members.contains(&actor.id())
            || actor.roles.iter().any(|r| m.roles.contains(&r.id))
    });
    if mentioned {
        Push::Mention
    } else {
        Push::Viewers
    }
}

impl Engine {
    /// Hands `item`, an event of channel `ch` at `seq` posted by `author` (a new message),
    /// to `m`'s connection as `push` says: queued in full, or marked for its digest.
    pub(super) fn deliver(
        &mut self,
        (c, m): (CommunityId, MemberId),
        now: u64,
        mut item: Queued,
        push: Push,
        author: Option<MemberId>,
    ) {
        let Some(conn) = self.conns.of_member(c, m).filter(|s| s.pushable(now)) else {
            return;
        };
        let mark = Mark {
            post: author.is_some_and(|a| a != m),
            mention: push == Push::Mention,
        };
        if let Some((ch, seq)) = item.channel {
            let viewing = conn.flow.digest.wants(ch);
            let marked = match push {
                Push::Full => false,
                _ if viewing => false,
                Push::Mention => {
                    item.channel = None;
                    true
                }
                Push::Viewers => true,
            };
            if marked {
                conn.flow.digest.mark(ch, seq, mark, now);
                let due = conn.flow.digest.due(DIGEST_MIN_MS);
                self.pushes.digest_at = earliest(self.pushes.digest_at, due);
                if push == Push::Viewers {
                    return;
                }
            }
        }
        conn.flow.queue.push_back(item);
        if conn.flow.queue.len() > QUEUE_MAX {
            conn.flow.stall();
        }
    }

    /// A connection's digest may now be due at `due` (it views a marked channel).
    pub(crate) fn digest_may_be_due(&mut self, due: Option<u64>) {
        self.pushes.digest_at = earliest(self.pushes.digest_at, due);
    }

    /// Queues `channel.activity` for every pushable connection whose digest is due: per
    /// member, its marked channels with their heads. Members of one community with the same
    /// channels share one text.
    pub(crate) fn send_digests(&mut self, now: u64) {
        if self.pushes.digest_at.is_none_or(|at| at > now) {
            return;
        }
        let active = self.active_counts(now);
        let mut next: Option<u64> = None;
        let mut texts: HashMap<(CommunityId, Heads), Arc<str>> = HashMap::new();
        let mut failed = None;
        let mut queued = Vec::new();
        for conn in self.conns.iter_mut_unmarked() {
            let Some((c, _)) = conn.binding.filter(|_| conn.pushable(now)) else {
                continue;
            };
            let interval = digest_ms(active.get(&c).copied().unwrap_or(0));
            match conn.flow.digest.due(interval) {
                None => continue,
                Some(at) if at > now => {
                    next = earliest(next, Some(at));
                    continue;
                }
                Some(_) => {}
            }
            let heads = (conn.flow.digest.take(now), conn.flow.digest.counts);
            let json = match texts.entry((c, heads)) {
                std::collections::hash_map::Entry::Occupied(e) => Arc::clone(e.get()),
                std::collections::hash_map::Entry::Vacant(e) => {
                    let (heads, counts) = &e.key().1;
                    match activity_json(c, heads, *counts, now) {
                        Ok(json) => Arc::clone(e.insert(json.into())),
                        Err(err) => {
                            failed = Some(err);
                            continue;
                        }
                    }
                }
            };
            conn.flow.queue.push_back(Queued {
                json,
                member_seq: None,
                channel: None,
                urgent: false,
            });
            queued.push(conn.tref.clone());
        }
        for tref in &queued {
            self.conns.touch(tref);
        }
        self.pushes.digest_at = next;
        if let Some(e) = failed {
            self.note(format!("channel.activity: {e}"));
        }
    }

    /// Active members per community: those with a pushable connection.
    pub(crate) fn active_counts(&self, now: u64) -> HashMap<CommunityId, usize> {
        let mut counts: HashMap<CommunityId, usize> = HashMap::new();
        for s in self.conns.iter().filter(|s| s.pushable(now)) {
            if let Some((c, _)) = s.binding {
                *counts.entry(c).or_default() += 1;
            }
        }
        counts
    }
}

/// The earlier of two optional times.
fn earliest(a: Option<u64>, b: Option<u64>) -> Option<u64> {
    match (a, b) {
        (Some(x), Some(y)) => Some(x.min(y)),
        (x, y) => x.or(y),
    }
}

/// The live `channel.activity` envelope for `heads`, with their counts when `counts`.
fn activity_json(
    c: CommunityId,
    heads: &[(ChannelId, Marked)],
    counts: bool,
    now: u64,
) -> serde_json::Result<String> {
    let event = Event::ChannelActivity(ChannelActivity {
        channels: heads
            .iter()
            .map(|(channel_id, m)| ActivityEntry {
                channel_id: *channel_id,
                head_seq: m.head,
                messages: counts.then_some(m.posts),
                mentions: counts.then_some(m.mentions),
            })
            .collect(),
    });
    event_envelope(&event, c, None, "live", now, None)
}
