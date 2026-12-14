//! Delivering signals (specification §10.5): live events to active members, outside the
//! in-flight window, dropped for a recipient that has events queued (backpressure).
//!
//! Recipients come from the in-memory connection table first; the database is read only
//! for those: one membership state per online member for presence, and for typing only the
//! members viewing the channel (and bots that asked for typing), with the community-wide
//! permission inputs read once per flush.

use std::collections::HashSet;

use zaun_community_protocol::event::{Event, PresenceSignal, PresenceSignals, TypingSignal};
use zaun_community_protocol::framing::{WHOLE_PREFIX, escaped_len};
use zaun_community_protocol::ids::{ChannelId, CommunityId, MemberId};
use zaun_community_protocol::limits::TYPING_COUNT_CAP;
use zaun_community_protocol::model::TypingMode;

use crate::Engine;
use crate::bot_policy::BOT_REF_PREFIX;
use crate::conn::{ConnState, Queued, SIGNALS_UNACKED_MAX};
use crate::pipeline::apply::frame;
use crate::repo::members::state as member_state;
use crate::service::presence::state::presence_ms;
use crate::service::{ChannelView, CommunityScope, event_envelope};
use crate::transport::{Effects, Outbound, TransportRef};

/// Whether others may see `conn`'s member as present (§10.5): a hosted bot while its local
/// connection is open; a member while its session is negotiated, not closing, not stalled
/// and active (a command or ack within 5 minutes).
pub(crate) fn presence_live(conn: &ConnState, now: u64) -> bool {
    conn.tref.0.starts_with(BOT_REF_PREFIX)
        || (conn.version.is_some() && !conn.closing && !conn.flow.stalled && conn.flow.active(now))
}

impl Engine {
    /// A new session (`session.hello` welcomed) starts without a presence: the client sets
    /// it again, and others see it offline unless it does so within the window. A hosted
    /// bot stays online while its connection is open.
    pub(crate) fn presence_after_hello(&mut self, tref: &TransportRef, now: u64) {
        if tref.0.starts_with(BOT_REF_PREFIX) {
            return;
        }
        if let Some((c, m)) = self.conns.get(tref).and_then(|s| s.binding) {
            self.host.presences.borrow_mut().remove(c, m, now);
        }
    }

    /// Sends the `signal.presence` lists that are due: per community one list per admitted,
    /// active member, without its own entry.
    pub(crate) fn flush_presence(&mut self, now: u64, out: &mut Effects) {
        // Active members are counted only for a community whose list goes now.
        let conns = &self.conns;
        let interval = |c: CommunityId| {
            let active = conns
                .iter()
                .filter(|s| s.pushable(now) && s.binding.is_some_and(|(bc, _)| bc == c))
                .count();
            presence_ms(active)
        };
        let due = self.host.presences.borrow_mut().take_due(now, interval);
        for (c, changed) in due {
            let db = self.db.conn();
            let targets: Vec<(TransportRef, MemberId)> = self
                .online(c, now)
                .into_iter()
                .filter(|(_, id)| {
                    member_state::state_of(db, c, *id)
                        .ok()
                        .flatten()
                        .is_some_and(|s| s.is_admitted())
                })
                .collect();
            if targets.is_empty() {
                continue;
            }
            let Some(list) = PresenceList::new(c, &changed, now, self.host.text_budget) else {
                continue;
            };
            for (tref, id) in targets {
                for json in list.events_for(id) {
                    self.send_signal(&tref, &json, out);
                }
            }
        }
    }

    /// Sends the `signal.typing` lists that are due: each viewer gets the channel's whole list
    /// without itself, and one that saw others typing gets the empty list once they stopped.
    pub(crate) fn flush_typing(&mut self, now: u64, out: &mut Effects) {
        for (c, ch, seq, before, typers) in self.guard.signals.take_due(now) {
            let online = self.online(c, now);
            if online.is_empty() {
                continue;
            }
            let db = self.db.conn();
            let Some(view) = ChannelView::load(db, c, ch).ok().flatten() else {
                continue;
            };
            let mode = view.rec.typing;
            if mode == TypingMode::Off {
                continue;
            }
            // Members looking at the channel, and bots that asked for typing (§8.13); the
            // bots are read only when someone online is not looking.
            let mut bots: Option<HashSet<MemberId>> = None;
            let mut looking = Vec::new();
            for (tref, id) in online {
                let viewing = self
                    .conns
                    .get(&tref)
                    .is_some_and(|s| s.flow.digest.viewing == crate::conn::Viewing::Channel(ch));
                let wants = !viewing && {
                    let bots = bots.get_or_insert_with(|| {
                        crate::repo::bots::list(db, c)
                            .map(|rows| rows.into_iter().map(|b| b.member_id).collect())
                            .unwrap_or_default()
                    });
                    bots.contains(&id)
                        && crate::repo::bots::wants_event(db, c, id, "signal.typing")
                            .unwrap_or(false)
                };
                if viewing || wants {
                    looking.push((tref, id));
                }
            }
            if looking.is_empty() {
                continue;
            }
            let Ok(scope) = CommunityScope::load(db, c, now) else {
                continue;
            };
            let targets: Vec<(TransportRef, MemberId)> = looking
                .into_iter()
                .filter(|(_, id)| {
                    scope
                        .actor(db, *id)
                        .ok()
                        .flatten()
                        .is_some_and(|a| a.state().is_admitted() && view.visible_to(&a, now))
                })
                .collect();
            for (tref, id) in targets {
                let others = |l: &[MemberId]| -> Vec<MemberId> {
                    l.iter().copied().filter(|t| *t != id).collect()
                };
                let member_ids = others(&typers);
                // Nobody else typed before or now: nothing changed for this viewer.
                if member_ids.is_empty() && others(&before).is_empty() {
                    continue;
                }
                let Some(event) = typing_event(ch, mode, member_ids, seq) else {
                    continue;
                };
                if let Ok(json) = event_envelope(&event, c, Some(ch), "live", now, None) {
                    self.send_typing(&tref, ch, json, out);
                }
            }
        }
    }

    /// The pushable connections bound to `c`, with their members.
    fn online(&self, c: CommunityId, now: u64) -> Vec<(TransportRef, MemberId)> {
        self.conns
            .iter()
            .filter(|s| s.pushable(now))
            .filter_map(|s| {
                s.binding
                    .filter(|b| b.0 == c)
                    .map(|b| (s.tref.clone(), b.1))
            })
            .collect()
    }

    /// Sends a signal outside the in-flight window; dropped under backpressure, and once
    /// [`SIGNALS_UNACKED_MAX`] signal-only messages went since the member's last ack or
    /// command (§10.5): a member that went away is not sent past its SMP queue. With
    /// `push.hold`, joins the pushes held for the connection. Returns whether it went.
    fn send_signal(&mut self, tref: &TransportRef, json: &str, out: &mut Effects) -> bool {
        let messages = frame(json, self.host.text_budget);
        let cost = u32::try_from(messages.len()).unwrap_or(u32::MAX);
        let Some(conn) = self.conns.get_mut(tref) else {
            return false;
        };
        // Pushes held for a busy connection (`push.hold`): the signal rides with them, in
        // one message, instead of a message of its own or none.
        if conn.flow.holding() && conn.quantum_safe() {
            conn.flow.queue.push_back(Queued {
                json: json.into(),
                member_seq: None,
                channel: None,
                urgent: false,
            });
            return true;
        }
        let capped = conn.flow.signals_unacked.saturating_add(cost) > SIGNALS_UNACKED_MAX;
        let held = !conn.flow.queue.is_empty() || !conn.flow.fits(cost) || !conn.quantum_safe();
        if capped || held {
            return false;
        }
        conn.flow.signals_unacked += cost;
        out.send.extend(messages.into_iter().map(|text| Outbound {
            to: tref.clone(),
            text,
        }));
        true
    }

    /// Sends channel `ch`'s typing list, or under backpressure holds it in place of the one
    /// held before (§10.5): the newest list is the one that must get through.
    fn send_typing(&mut self, tref: &TransportRef, ch: ChannelId, json: String, out: &mut Effects) {
        let sent = self.send_signal(tref, &json, out);
        if let Some(conn) = self.conns.get_mut(tref) {
            if sent {
                conn.flow.typing_held.remove(&ch);
            } else {
                conn.flow.typing_held.insert(ch, json);
            }
        }
    }

    /// Sends the typing lists `tref` holds, now that an ack or a command may have made room.
    pub(crate) fn release_typing(&mut self, tref: &TransportRef, out: &mut Effects) {
        let held = self
            .conns
            .get_mut(tref)
            .map(|c| std::mem::take(&mut c.flow.typing_held))
            .unwrap_or_default();
        for (ch, json) in held {
            self.send_typing(tref, ch, json, out);
        }
    }
}

/// One window's `signal.presence` list, split into events that each fit one transport message
/// where the entries allow. Each entry is serialised once; a recipient that is itself listed
/// gets only the event holding its own entry rebuilt without it, the others shared.
struct PresenceList {
    /// The envelope text before and after the entries.
    around: (String, String),
    /// Each event's members and entry texts, and the event itself.
    chunks: Vec<(Vec<MemberId>, Vec<String>, std::rc::Rc<str>)>,
}

impl PresenceList {
    fn new(c: CommunityId, changed: &[PresenceSignal], now: u64, budget: usize) -> Option<Self> {
        let event = Event::SignalPresence(PresenceSignals {
            presences: Vec::new(),
        });
        let empty = event_envelope(&event, c, None, "live", now, None).ok()?;
        // The envelope's keys are written sorted, so the list's text is the one `[]` after
        // `"presences":`; entries go between the brackets as `serde_json` writes them.
        let marker = "\"presences\":[";
        let at = empty.find(marker)? + marker.len();
        let around = (empty.get(..at)?.to_owned(), empty.get(at..)?.to_owned());
        let room = budget.saturating_sub(WHOLE_PREFIX.len() + escaped_len(&empty));
        let mut chunks = Vec::new();
        let (mut ids, mut texts, mut size) = (Vec::new(), Vec::new(), 0);
        for p in changed {
            let text = serde_json::to_string(p).ok()?;
            let len = escaped_len(&text) + 1;
            if !texts.is_empty() && size + len > room {
                let json = wrap(&around, &texts);
                chunks.push((std::mem::take(&mut ids), std::mem::take(&mut texts), json));
                size = 0;
            }
            size += len;
            ids.push(p.member_id);
            texts.push(text);
        }
        if !texts.is_empty() {
            let json = wrap(&around, &texts);
            chunks.push((ids, texts, json));
        }
        Some(Self { around, chunks })
    }

    /// The events for `recipient`: every chunk, without its own entry.
    fn events_for(&self, recipient: MemberId) -> Vec<std::rc::Rc<str>> {
        let mut out = Vec::with_capacity(self.chunks.len());
        for (ids, texts, json) in &self.chunks {
            match ids.iter().position(|m| *m == recipient) {
                None => out.push(std::rc::Rc::clone(json)),
                Some(_) if ids.len() == 1 => {}
                Some(i) => {
                    let rest: Vec<String> = texts
                        .iter()
                        .enumerate()
                        .filter(|(j, _)| *j != i)
                        .map(|(_, t)| t.clone())
                        .collect();
                    out.push(wrap(&self.around, &rest));
                }
            }
        }
        out
    }
}

/// An envelope around entry texts.
fn wrap(around: &(String, String), texts: &[String]) -> std::rc::Rc<str> {
    format!("{}{}{}", around.0, texts.join(","), around.1).into()
}

/// The `signal.typing` list a viewer gets for the `others` typing (never themselves): their
/// ids in a `named` channel, only how many (0 to 3, 3 for "three or more") in an `anonymous`
/// one; empty when nobody else types; nothing in an `off` channel.
fn typing_event(ch: ChannelId, mode: TypingMode, others: Vec<MemberId>, seq: u64) -> Option<Event> {
    let (member_ids, count) = match mode {
        TypingMode::Named => (others, None),
        TypingMode::Anonymous => {
            let n = u32::try_from(others.len()).unwrap_or(u32::MAX);
            (Vec::new(), Some(n.min(TYPING_COUNT_CAP)))
        }
        TypingMode::Off => return None,
    };
    Some(Event::SignalTyping(TypingSignal {
        channel_id: ch,
        member_ids,
        count,
        typing_seq: seq,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use zaun_community_protocol::command::signal::PresenceStatus;

    #[test]
    fn a_long_presence_list_is_split_into_events_that_each_fit_one_message() {
        let c = CommunityId::from_bytes([7; 32]);
        let changed: Vec<PresenceSignal> = (0..40u8)
            .map(|i| PresenceSignal {
                member_id: MemberId::from_bytes([i; 16]),
                status: PresenceStatus::Online,
                activity: None,
            })
            .collect();
        let budget = 1_000;
        let me = changed[3].member_id;
        let list = PresenceList::new(c, &changed, 1, budget).unwrap();
        let events = list.events_for(me);
        assert!(events.len() > 1);
        // The same text as serialising the event whole.
        let whole = |presences: Vec<PresenceSignal>| {
            let event = Event::SignalPresence(PresenceSignals { presences });
            event_envelope(&event, c, None, "live", 1, None).unwrap()
        };
        let all = list.events_for(MemberId::from_bytes([200; 16]));
        let first: Vec<PresenceSignal> = changed
            .iter()
            .take(list.chunks[0].0.len())
            .cloned()
            .collect();
        assert_eq!(&*all[0], whole(first).as_str());
        let mut seen = Vec::new();
        for json in &events {
            assert_eq!(frame(json, budget).len(), 1, "one message each");
            let v: serde_json::Value = serde_json::from_str(json).unwrap();
            for p in v["body"]["presences"].as_array().unwrap() {
                seen.push(serde_json::from_value::<MemberId>(p["member_id"].clone()).unwrap());
            }
        }
        let want: Vec<MemberId> = changed
            .iter()
            .map(|p| p.member_id)
            .filter(|m| *m != me)
            .collect();
        assert_eq!(seen, want, "in order, without the recipient's own entry");
    }
}
