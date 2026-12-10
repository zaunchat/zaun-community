//! The steady workload: posts across channels, edits, deletes, reactions, pins, typing,
//! presence, attachments, role changes, voice joins, counting moves and passers-by, drawn from
//! the seeded generator.

use serde_json::json;

use super::jobs::Job;
use super::ledger::Msg;
use super::member::Tag;
use super::util::now_ms;
use super::world::World;
use crate::e2e::flow::session;

const EMOJI: [&str; 6] = ["👍", "🎉", "❤️", "😂", "👀", "🔥"];
const WORDS: [&str; 12] = [
    "relay", "ratchet", "welcome", "cursor", "restart", "queue", "channel", "member", "update",
    "crash", "soak", "bot",
];

#[derive(Debug, Clone, Copy)]
enum Act {
    Post,
    Edit,
    Delete,
    React,
    Pin,
    Typing,
    Presence,
    Count,
    Attachment,
    Role,
    Voice,
    Passerby,
    Ticket,
}

const ACTS: [(Act, u32); 13] = [
    (Act::Post, 40),
    (Act::Edit, 7),
    (Act::Delete, 4),
    (Act::React, 10),
    (Act::Pin, 2),
    (Act::Typing, 8),
    (Act::Presence, 3),
    (Act::Count, 10),
    (Act::Attachment, 2),
    (Act::Role, 1),
    (Act::Voice, 1),
    (Act::Passerby, 1),
    (Act::Ticket, 1),
];

impl World {
    /// A random ready core client, if any.
    fn someone(&mut self) -> Option<usize> {
        let ready: Vec<usize> = (0..self.members.len())
            .filter(|&i| self.members[i].core && self.members[i].ready())
            .collect();
        (!ready.is_empty()).then(|| ready[self.rng.below(ready.len())])
    }

    /// One workload step.
    pub fn act(&mut self) {
        let weights: Vec<u32> = ACTS.iter().map(|(_, w)| *w).collect();
        let act = ACTS[self.rng.weighted(&weights)].0;
        let Some(who) = self.someone() else {
            return;
        };
        match act {
            Act::Post => {
                let ch = self.rng.pick(&self.chans.clone()).id.clone();
                self.post(who, &ch, false, false);
            }
            Act::Edit => {
                if let Some(m) = self.own_recent(who) {
                    let n = self.ledger.token();
                    let content = format!("{} (edit {n})", self.ledger.msgs[m].content);
                    let id = self.ledger.msgs[m].id.clone().unwrap();
                    let ch = self.ledger.msgs[m].channel.clone();
                    self.ledger.msgs[m].edited_to = Some(content.clone());
                    let body = json!({"message_id": id, "content": content});
                    if self.members[who]
                        .send("message.edit", body, Some(&ch), Tag::Edit(m))
                        .is_err()
                    {
                        self.ledger.msgs[m].edited_to = None;
                    }
                }
            }
            Act::Delete => {
                if let Some(m) = self.own_recent(who) {
                    let id = self.ledger.msgs[m].id.clone().unwrap();
                    let ch = self.ledger.msgs[m].channel.clone();
                    self.ledger.msgs[m].deleted_by_test = true;
                    let body = json!({"message_id": id});
                    if self.members[who]
                        .send("message.delete", body, Some(&ch), Tag::Delete(m))
                        .is_err()
                    {
                        self.ledger.msgs[m].deleted_by_test = false;
                    }
                }
            }
            Act::React => {
                if let Some(m) = self.recent_any() {
                    let emoji = (*self.rng.pick(&EMOJI)).to_owned();
                    let id = self.ledger.msgs[m].id.clone().unwrap();
                    let ch = self.ledger.msgs[m].channel.clone();
                    let body = json!({"message_id": id, "emoji": emoji});
                    let _ = self.members[who].send(
                        "reaction.add",
                        body,
                        Some(&ch),
                        Tag::React(m, emoji),
                    );
                }
            }
            Act::Pin => {
                if let Some(m) = self.recent_any() {
                    let id = self.ledger.msgs[m].id.clone().unwrap();
                    let ch = self.ledger.msgs[m].channel.clone();
                    let kind = if self.rng.chance(0.7) {
                        "message.pin"
                    } else {
                        "message.unpin"
                    };
                    let _ =
                        self.members[0].send(kind, json!({"message_id": id}), Some(&ch), Tag::None);
                }
            }
            Act::Typing => {
                let ch = self.rng.pick(&self.chans.clone()).id.clone();
                let stopped = self.rng.chance(0.3);
                self.members[who].signal(
                    "signal.typing",
                    json!({"channel_id": ch, "stopped": stopped}),
                    Some(&ch),
                );
            }
            Act::Presence => {
                let status = *self.rng.pick(&["online", "idle", "dnd", "online"]);
                self.members[who].signal("signal.presence", json!({"status": status}), None);
            }
            Act::Count => self.count_move(who),
            Act::Attachment => {
                if self.cfg.xftp.is_none() {
                    return;
                }
                let ch = self.chans[0].id.clone();
                let large = self.rng.chance(0.35);
                let size = if large {
                    self.rng.range(600_000, 1_400_000) as usize
                } else {
                    self.rng.range(1_000, 9_000) as usize
                };
                let keep = self.rng.chance(0.5);
                self.start_attachment(who, ch, size, keep);
            }
            Act::Role => {
                if let Some(role) = self.role.clone() {
                    // m1 and m2 never get it: they open the tickets (a role above the Tickets
                    // bot's keeps it from letting them into their ticket; see final_bot_logs).
                    let target = self.rng.range(
                        3.min(self.cfg.clients as u64 - 1),
                        self.cfg.clients as u64 - 1,
                    ) as usize;
                    let member = self.members[target].member_id.clone();
                    let add = self.rng.chance(0.5);
                    let body = if add {
                        json!({"member_id": member, "add": [role], "remove": []})
                    } else {
                        json!({"member_id": member, "add": [], "remove": [role]})
                    };
                    let _ = self.members[0].send("member.roles.update", body, None, Tag::None);
                }
            }
            Act::Voice => {
                if let Some(v) = self.voice.clone() {
                    let kp: Vec<u8> = (0..4_680u32).map(|i| (i as u8) ^ (who as u8)).collect();
                    let join = self.rng.chance(0.6);
                    if join {
                        let body =
                            json!({"key_package": zaun_community_protocol::b64::encode(&kp)});
                        let _ = self.members[who].send("voice.join", body, Some(&v.id), Tag::None);
                    } else {
                        let _ = self.members[who].send(
                            "voice.leave",
                            json!({}),
                            Some(&v.id),
                            Tag::None,
                        );
                    }
                }
            }
            Act::Ticket => self.open_ticket(who),
            Act::Passerby => {
                let busy = self
                    .jobs
                    .iter()
                    .filter(|j| matches!(j, Job::Passerby { done: false, .. }))
                    .count();
                if busy == 0 && self.passersby < 40 {
                    self.passerby_joins();
                }
            }
        }
    }

    /// Posts a fresh message from `who` in `ch`.
    pub fn post(&mut self, who: usize, ch: &str, counting: bool, wrong: bool) -> Option<usize> {
        let n = self.ledger.token();
        let content = if counting {
            String::new()
        } else {
            let a = self.rng.pick(&WORDS);
            let b = self.rng.pick(&WORDS);
            format!("soak#{n} {} {a} {b}", self.members[who].name)
        };
        self.post_text(who, ch, content, counting, wrong)
    }

    pub fn post_text(
        &mut self,
        who: usize,
        ch: &str,
        content: String,
        counting: bool,
        wrong: bool,
    ) -> Option<usize> {
        let m = self.ledger.post(Msg {
            channel: ch.to_owned(),
            author: who,
            content: content.clone(),
            sent_at: now_ms(),
            id: None,
            seq: None,
            refused: false,
            deleted_by_test: false,
            expect_bot_delete: wrong,
            counting,
            edited_to: None,
            attachment: None,
        });
        let body = json!({"content": content});
        match self.members[who].send("message.send", body, Some(ch), Tag::Post(m)) {
            Ok(_) => Some(m),
            Err(_) => {
                self.ledger.msgs[m].refused = true;
                None
            }
        }
    }

    /// One of `who`'s answered, live messages from the last few minutes (not a counting move).
    fn own_recent(&mut self, who: usize) -> Option<usize> {
        let since = now_ms().saturating_sub(300_000);
        let mine: Vec<usize> = (0..self.ledger.msgs.len())
            .rev()
            .take(400)
            .filter(|&i| {
                let m = &self.ledger.msgs[i];
                m.author == who
                    && m.id.is_some()
                    && !m.refused
                    && !m.deleted_by_test
                    && !m.counting
                    && m.sent_at > since
                    && m.attachment.is_none()
            })
            .collect();
        (!mine.is_empty()).then(|| mine[self.rng.below(mine.len())])
    }

    /// Any answered, live message from the last few minutes (not a counting move).
    fn recent_any(&mut self) -> Option<usize> {
        let since = now_ms().saturating_sub(300_000);
        let some: Vec<usize> = (0..self.ledger.msgs.len())
            .rev()
            .take(400)
            .filter(|&i| {
                let m = &self.ledger.msgs[i];
                m.id.is_some()
                    && !m.refused
                    && !m.deleted_by_test
                    && !m.counting
                    && m.sent_at > since
            })
            .collect();
        (!some.is_empty()).then(|| some[self.rng.below(some.len())])
    }

    /// A new client joins through the invitation, says something, and leaves a minute later.
    pub fn passerby_joins(&mut self) {
        let Some(link) = self.link.clone() else {
            return;
        };
        self.passersby += 1;
        let name: &'static str = Box::leak(format!("p{}", self.passersby).into_boxed_str());
        let mut m = self.new_peer(name, session(link.session_config()));
        m.core = false;
        let i = self.members.len();
        self.members.push(m);
        let t0 = now_ms();
        self.members[i].peer.connect(&link.host_address);
        let now = self.members[i].peer.now();
        let _ = self.members[i].peer.session.hello(now);
        self.members[i].peer.flush();
        if !self.wait_until(120, |w| w.members[i].ready()) {
            self.f.fail(
                "recover.ready",
                format!("passer-by {name}: no welcome within 120 s of connecting"),
            );
            self.members[i].sleep();
            return;
        }
        let key = zaun_community_protocol::client::member::generate_member_key().unwrap();
        let challenge = self.members[i].peer.session.host_challenge().unwrap();
        let body = zaun_community_protocol::client::member::redeem_body(
            &link,
            &key,
            challenge,
            name,
            now_ms(),
        )
        .unwrap();
        match self.call(
            i,
            "invite.redeem",
            serde_json::to_value(&body).unwrap(),
            None,
            120,
        ) {
            Ok(v) => {
                self.members[i].member_id = v["member_id"].as_str().unwrap_or_default().to_owned();
                let ms = now_ms() - t0;
                let calm = self.calm();
                self.ledger
                    .latency("join (connect + hello + invite.redeem)", ms, calm);
                self.event(format!(
                    "passer-by {name} joined as {}",
                    self.members[i].member_id
                ));
                let ch = self.chans[0].id.clone();
                self.post(i, &ch, false, false);
                let stay = self.rng.range(40_000, 90_000);
                self.jobs.push(Job::Passerby {
                    idx: i,
                    leave_at: now_ms() + stay,
                    done: false,
                });
            }
            Err(e) => {
                self.f.fail(
                    "recover.ready",
                    format!("passer-by {name}: invite.redeem: {e}"),
                );
                self.members[i].sleep();
            }
        }
    }

    pub fn passerby_leaves(&mut self, j: usize, i: usize) {
        if let Some(Job::Passerby { done, .. }) = self.jobs.get_mut(j) {
            *done = true;
        }
        let name = self.members[i].name;
        if self.members[i].ready() {
            let _ = self.members[i].send("community.leave", json!({}), None, Tag::None);
            self.idle(3_000);
        }
        self.members[i].sleep();
        self.event(format!("passer-by {name} left"));
    }
}
