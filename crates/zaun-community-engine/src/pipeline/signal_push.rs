//! Delivering signals (specification §10.5): live events to active members, outside the
//! in-flight window, dropped for a recipient that has events queued (backpressure).
//!
//! Recipients come from the in-memory connection table first; the database is read only
//! for those: one membership state per online member for presence, and for typing only the
//! members viewing the channel (and bots that asked for typing), with the community-wide
//! permission inputs read once per flush.

use std::collections::{HashMap, HashSet};

use zaun_community_protocol::event::{Event, PresenceSignal, PresenceSignals, TypingSignal};
use zaun_community_protocol::framing::{WHOLE_PREFIX, escaped_len};
use zaun_community_protocol::ids::{ChannelId, CommunityId, MemberId};
use zaun_community_protocol::limits::TYPING_COUNT_CAP;
use zaun_community_protocol::model::TypingMode;

use super::frame;
use crate::Engine;
use crate::bot_policy::BOT_REF_PREFIX;
use crate::conn::{ACTIVE_MS, ConnState};
use crate::repo::member_state;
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

    /// Notes which members' connections stopped or started being live (inactive, stalled,
    /// closing; §10.5), then sends the lists that are due.
    pub(crate) fn presence_timers(&mut self, now: u64, out: &mut Effects) {
        // A member with several connections is live while any of them is.
        let mut live: HashMap<(CommunityId, MemberId), bool> = HashMap::new();
        for s in self.conns.iter() {
            if let Some(key) = s.binding {
                *live.entry(key).or_default() |= presence_live(s, now);
            }
        }
        {
            let mut presences = self.host.presences.borrow_mut();
            for ((c, m), l) in live {
                presences.set_live(c, m, l, now);
            }
        }
        self.flush_presence(now, out);
    }

    /// When presence next needs the timers: a list due, or a member others see present
    /// becoming inactive.
    pub(crate) fn next_presence_deadline(&self) -> Option<u64> {
        let presences = self.host.presences.borrow();
        let inactive = self
            .conns
            .iter()
            .filter(|s| !s.tref.0.starts_with(BOT_REF_PREFIX))
            .filter_map(|s| s.binding.map(|(c, m)| (s, c, m)))
            .filter(|(_, c, m)| presences.visible(*c, *m))
            .map(|(s, _, _)| s.flow.last_active_ms.saturating_add(ACTIVE_MS + 1));
        inactive.chain(presences.next_due()).min()
    }

    /// Sends the `signal.presence` lists that are due: per community one list per admitted,
    /// active member, without its own entry.
    pub(crate) fn flush_presence(&mut self, now: u64, out: &mut Effects) {
        let due = self.host.presences.borrow_mut().take_due(now);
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
            let budget = self.host.text_budget;
            let everyone = presence_events(c, &changed, None, now, budget);
            for (tref, id) in targets {
                let listed = changed.iter().any(|p| p.member_id == id);
                let own;
                let events = if listed {
                    own = presence_events(c, &changed, Some(id), now, budget);
                    &own
                } else {
                    &everyone
                };
                for json in events {
                    self.send_signal(&tref, json, out);
                }
            }
        }
    }

    /// Sends the coalesced `signal.typing` events that are due.
    pub(crate) fn flush_typing(&mut self, now: u64, out: &mut Effects) {
        for (c, ch, typers) in self.guard.signals.take_due(now) {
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
                let viewing = self.guard.signals.viewing(c, id) == Some(ch);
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
                let member_ids: Vec<MemberId> =
                    typers.iter().copied().filter(|t| *t != id).collect();
                let Some(event) = typing_event(ch, mode, member_ids) else {
                    continue;
                };
                if let Ok(json) = event_envelope(&event, c, Some(ch), "live", now, None) {
                    self.send_signal(&tref, &json, out);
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

    /// Sends a signal outside the in-flight window; dropped under backpressure.
    fn send_signal(&mut self, tref: &TransportRef, json: &str, out: &mut Effects) {
        let messages = frame(json, self.host.text_budget);
        let cost = u32::try_from(messages.len()).unwrap_or(u32::MAX);
        let Some(conn) = self.conns.get(tref) else {
            return;
        };
        if !conn.flow.queue.is_empty() || !conn.flow.fits(cost) {
            return;
        }
        out.send.extend(messages.into_iter().map(|text| Outbound {
            to: tref.clone(),
            text,
        }));
    }
}

/// The `signal.presence` events carrying `changed` (without `except`'s own entry), each
/// small enough for one transport message of `budget` bytes where the entries allow.
fn presence_events(
    c: CommunityId,
    changed: &[PresenceSignal],
    except: Option<MemberId>,
    now: u64,
    budget: usize,
) -> Vec<String> {
    let envelope = |presences: Vec<PresenceSignal>| {
        let event = Event::SignalPresence(PresenceSignals { presences });
        event_envelope(&event, c, None, "live", now, None).ok()
    };
    let Some(empty) = envelope(Vec::new()) else {
        return Vec::new();
    };
    let room = budget.saturating_sub(WHOLE_PREFIX.len() + escaped_len(&empty));
    let mut out = Vec::new();
    let mut chunk: Vec<PresenceSignal> = Vec::new();
    let mut size = 0;
    for p in changed.iter().filter(|p| Some(p.member_id) != except) {
        let len = serde_json::to_string(p).map_or(0, |j| escaped_len(&j)) + 1;
        if !chunk.is_empty() && size + len > room {
            out.extend(envelope(std::mem::take(&mut chunk)));
            size = 0;
        }
        size += len;
        chunk.push(p.clone());
    }
    if !chunk.is_empty() {
        out.extend(envelope(chunk));
    }
    out
}

/// The `signal.typing` a viewer gets for the `others` typing (never themselves): their ids in a
/// `named` channel, only how many (1, 2, or 3 for "three or more") in an `anonymous` one;
/// nothing when nobody else types or the channel is `off`.
fn typing_event(ch: ChannelId, mode: TypingMode, others: Vec<MemberId>) -> Option<Event> {
    if others.is_empty() {
        return None;
    }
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
        let events = presence_events(c, &changed, Some(me), 1, budget);
        assert!(events.len() > 1);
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
