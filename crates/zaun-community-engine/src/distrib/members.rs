//! Coalescing `member.joined`, `member.left` and `member.updated` (specification §10.5):
//! live events to every active member of a community, so a wave of joins or status changes
//! would cost every member one message each. They are collected per community and flushed
//! at most once per [`BATCH_MS`]; each recipient gets its share in order, in one `events`
//! batch where they fit. The first event after a quiet interval goes at once. Each
//! audience is resolved at the flush, among the members online then.

use std::collections::HashMap;
use std::sync::Arc;

use zaun_community_protocol::ids::{CommunityId, MemberId};

use crate::Engine;
use crate::conn::Queued;
use crate::service::{Audience, LiveEvent, resolve_audience_among};

/// At most one batch of member events per community per this many ms.
pub const BATCH_MS: u64 = 3_000;

/// The live event types collected into batches, as their envelope's key-sorted text ends:
/// `type` comes last but `v`, and a body string never holds an unescaped quote.
const BATCHED: [&str; 3] = [
    r#","type":"member.joined","v":"#,
    r#","type":"member.left","v":"#,
    r#","type":"member.updated","v":"#,
];

/// Whether `json`, a live envelope, is one of the [`BATCHED`] types.
pub(super) fn batched(json: &str) -> bool {
    BATCHED.iter().any(|t| json.contains(t))
}

/// One community's collection.
#[derive(Debug, Default)]
struct Batch {
    /// Waiting events, oldest first.
    events: Vec<LiveEvent>,
    /// When the next batch may go.
    next_at: u64,
}

/// The member-event batches of one engine. Eviction: a community's entry leaves once its
/// events went and its interval passed ([`MemberBatches::take_due`]).
#[derive(Debug, Default)]
pub struct MemberBatches {
    batches: HashMap<CommunityId, Batch>,
}

impl MemberBatches {
    /// Collects `live`.
    pub(crate) fn add(&mut self, live: LiveEvent) {
        self.batches
            .entry(live.community)
            .or_default()
            .events
            .push(live);
    }

    /// When the next batch is due.
    #[must_use]
    pub(crate) fn next_due(&self) -> Option<u64> {
        self.batches
            .values()
            .filter(|b| !b.events.is_empty())
            .map(|b| b.next_at)
            .min()
    }

    /// The communities' events due at `now`; each one's next batch waits [`BATCH_MS`].
    fn take_due(&mut self, now: u64) -> Vec<(CommunityId, Vec<LiveEvent>)> {
        self.batches
            .retain(|_, b| !b.events.is_empty() || now < b.next_at);
        let mut out = Vec::new();
        for (c, b) in &mut self.batches {
            if !b.events.is_empty() && b.next_at <= now {
                b.next_at = now.saturating_add(BATCH_MS);
                out.push((*c, std::mem::take(&mut b.events)));
            }
        }
        out
    }
}

impl Engine {
    /// Queues the due member-event batches for the active members of their audiences.
    pub(crate) fn flush_member_batches(&mut self, now: u64) {
        for (c, events) in self.pushes.batches.take_due(now) {
            let mut online: Vec<MemberId> = self
                .conns
                .iter()
                .filter(|s| s.pushable(now))
                .filter_map(|s| s.binding.filter(|(bc, _)| *bc == c).map(|(_, m)| m))
                .collect();
            online.sort_unstable();
            online.dedup();
            if online.is_empty() {
                continue;
            }
            // Each distinct audience is resolved once.
            let mut resolved: Vec<(Audience, Vec<MemberId>)> = Vec::new();
            let mut per_member: HashMap<MemberId, Vec<Arc<str>>> = HashMap::new();
            for e in &events {
                let at = match resolved.iter().position(|(a, _)| *a == e.audience) {
                    Some(i) => i,
                    None => {
                        let db = self.db.conn();
                        match resolve_audience_among(db, c, &e.audience, now, &online) {
                            Ok(members) => resolved.push((e.audience.clone(), members)),
                            Err(err) => {
                                self.note(format!("member batch audience: {err}"));
                                continue;
                            }
                        }
                        resolved.len() - 1
                    }
                };
                let json: Arc<str> = Arc::from(e.json.as_str());
                for m in &resolved[at].1 {
                    per_member.entry(*m).or_default().push(Arc::clone(&json));
                }
            }
            for (m, texts) in per_member {
                for json in texts {
                    let item = Queued {
                        json,
                        member_seq: None,
                        channel: None,
                        urgent: false,
                    };
                    self.enqueue(c, m, now, item);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn member_events_are_recognised_by_their_type_only() {
        let joined = r#"{"actor_id":null,"body":{"display_name":"\"type\":\"member.left\",\"v\":"},"community_id":"x","stream":"live","timestamp":1,"type":"member.joined","v":1}"#;
        assert!(batched(joined));
        let other = r#"{"actor_id":null,"body":{"display_name":"\",\"type\":\"member.left\",\"v\":"},"community_id":"x","stream":"live","timestamp":1,"type":"member.removed","v":1}"#;
        assert!(!batched(other));
    }

    #[test]
    fn one_batch_per_interval_and_the_first_goes_at_once() {
        let c = CommunityId::from_bytes([1; 32]);
        let live = |n: u8| LiveEvent {
            community: c,
            audience: Audience::Bound,
            json: format!("{n}"),
        };
        let mut b = MemberBatches::default();
        b.add(live(1));
        assert_eq!(b.next_due(), Some(0));
        assert_eq!(b.take_due(0)[0].1.len(), 1);
        b.add(live(2));
        b.add(live(3));
        assert_eq!(b.next_due(), Some(BATCH_MS));
        assert!(b.take_due(BATCH_MS - 1).is_empty());
        let due = b.take_due(BATCH_MS);
        let texts: Vec<&str> = due[0].1.iter().map(|e| e.json.as_str()).collect();
        assert_eq!(texts, ["2", "3"], "in order");
        assert!(b.take_due(3 * BATCH_MS).is_empty());
        assert!(b.batches.is_empty(), "forgotten once quiet");
    }
}
