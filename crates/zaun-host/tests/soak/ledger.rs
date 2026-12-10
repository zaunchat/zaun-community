//! What the soak did and what every client saw: the ground truth the invariants are checked
//! against.

use std::collections::{BTreeMap, HashMap, HashSet};

use serde_json::Value;

use super::report::Findings;

/// One message the soak posted.
#[derive(Debug, Clone)]
pub struct Msg {
    pub channel: String,
    pub author: usize,
    pub content: String,
    pub sent_at: u64,
    pub id: Option<String>,
    pub seq: Option<u64>,
    /// The send was refused (the message does not exist).
    pub refused: bool,
    /// Deleted by the soak itself.
    pub deleted_by_test: bool,
    /// A counting move the bot must delete (a wrong number).
    pub expect_bot_delete: bool,
    /// A counting move (the bot must keep it).
    pub counting: bool,
    /// The latest content the soak set by an edit.
    pub edited_to: Option<String>,
    /// Carries an attachment (id).
    pub attachment: Option<String>,
}

/// A message someone else posted (a bot), as the owner saw it.
#[derive(Debug, Clone)]
pub struct Foreign {
    pub channel: String,
    pub author: String,
    pub content: String,
    pub components: Value,
    pub at: u64,
    pub deleted: bool,
}

#[derive(Default)]
pub struct Ledger {
    pub msgs: Vec<Msg>,
    pub by_content: HashMap<String, usize>,
    pub by_id: HashMap<String, usize>,
    /// Message ids each content was created under (more than one: a duplicate send).
    pub ids_of_content: HashMap<String, HashSet<String>>,
    /// `message.created` deliveries per (member, message id), and the first arrival.
    pub seen: HashMap<(usize, String), (u32, u64)>,
    /// The highest channel sequence each member applied per channel, and the set it saw.
    pub last_seq: HashMap<(usize, String), u64>,
    pub seqs_seen: HashMap<(usize, String), HashSet<u64>>,
    /// Deletions seen by the owner: message id → actor.
    pub deleted: HashMap<String, Option<String>>,
    /// Messages by others (bots), by id, as the owner saw them.
    pub foreign: BTreeMap<String, Foreign>,
    /// Message events redelivered to a member (the same id again): counted, not failed (§9.4:
    /// events are idempotent upserts).
    pub redelivered: u64,
    /// Members that joined while the soak ran (member id → when).
    pub joined: Vec<(String, u64)>,
    /// Channels bots created: (channel id, bot member id, when).
    pub bot_channels: Vec<(String, String, u64)>,
    /// Channels bots updated: (channel id, when).
    pub bot_channel_updates: Vec<(String, u64)>,
    /// Bot member ids (base64url).
    pub bot_members: HashSet<String>,
    /// Latency samples: kind → (ms, calm).
    pub latency: BTreeMap<String, Vec<(u64, bool)>>,
    /// Delivery latency send → each other member's `message.created`, (ms, calm).
    pub delivery: Vec<(u64, bool)>,
    next: u64,
}

impl Ledger {
    /// A unique tag for a new post.
    pub fn token(&mut self) -> u64 {
        self.next += 1;
        self.next
    }

    pub fn post(&mut self, m: Msg) -> usize {
        let i = self.msgs.len();
        self.by_content.insert(m.content.clone(), i);
        self.msgs.push(m);
        i
    }

    /// The answer to a post.
    pub fn posted(&mut self, i: usize, result: &Result<Value, Value>) {
        match result {
            Ok(v) => {
                let id = v["message_id"].as_str().unwrap_or_default().to_owned();
                self.msgs[i].seq = v["sequence"].as_u64();
                self.by_id.insert(id.clone(), i);
                self.msgs[i].id = Some(id);
            }
            Err(_) => self.msgs[i].refused = true,
        }
    }

    /// A `message.created` (or any channel-stream event) seen by `member`.
    #[allow(clippy::too_many_arguments)]
    pub fn saw(
        &mut self,
        member: usize,
        kind: &str,
        channel: Option<&str>,
        seq: Option<u64>,
        body: &Value,
        at: u64,
        calm: bool,
        f: &mut Findings,
        name: &str,
    ) {
        if let (Some(ch), Some(seq)) = (channel, seq) {
            let key = (member, ch.to_owned());
            let fresh = self.seqs_seen.entry(key.clone()).or_default().insert(seq);
            let last = self.last_seq.entry(key).or_insert(0);
            if fresh && seq > *last {
                f.pass("delivery.order");
            }
            if fresh && seq < *last {
                f.fail(
                    "delivery.order",
                    format!(
                        "{name} got channel_seq {seq} ({kind}) in {ch} after {last}: out of order"
                    ),
                );
            }
            *last = (*last).max(seq);
        }
        if kind != "message.created" {
            return;
        }
        let id = body["message_id"].as_str().unwrap_or_default().to_owned();
        let content = body["content"].as_str().unwrap_or_default();
        if let Some(&i) = self.by_content.get(content) {
            self.ids_of_content
                .entry(content.to_owned())
                .or_default()
                .insert(id.clone());
            if self.msgs[i].author != member {
                self.delivery
                    .push((at.saturating_sub(self.msgs[i].sent_at), calm));
            }
        }
        let e = self.seen.entry((member, id)).or_insert((0, at));
        e.0 += 1;
        if e.0 > 1 {
            self.redelivered += 1;
        }
    }

    pub fn latency(&mut self, kind: &str, ms: u64, calm: bool) {
        self.latency
            .entry(kind.to_owned())
            .or_default()
            .push((ms, calm));
    }

    /// Messages that exist and must stay: answered, not deleted by the soak or the bot by
    /// rule.
    pub fn kept(&self) -> impl Iterator<Item = &Msg> {
        self.msgs
            .iter()
            .filter(|m| m.id.is_some() && !m.refused && !m.deleted_by_test && !m.expect_bot_delete)
    }
}
