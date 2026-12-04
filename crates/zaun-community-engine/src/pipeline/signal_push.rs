//! Delivering signals (specification §10.5): live events to active members, outside the
//! in-flight window, dropped for a recipient that has events queued (backpressure).

use zaun_community_protocol::command::signal::PresenceStatus;
use zaun_community_protocol::event::{Event, PresenceSignal, TypingSignal};
use zaun_community_protocol::ids::{ChannelId, CommunityId, MemberId};
use zaun_community_protocol::limits::TYPING_COUNT_CAP;
use zaun_community_protocol::model::TypingMode;

use super::frame;
use crate::Engine;
use crate::service::{Actor, ChannelView, event_envelope};
use crate::transport::{Effects, Outbound, TransportRef};

impl Engine {
    /// Pushes `signal.presence` to the other admitted, active members.
    pub(super) fn push_presence(
        &mut self,
        (c, m): (CommunityId, MemberId),
        status: PresenceStatus,
        activity: Option<String>,
        now: u64,
        out: &mut Effects,
    ) {
        let event = Event::SignalPresence(PresenceSignal {
            member_id: m,
            status,
            activity,
        });
        let Ok(json) = event_envelope(&event, c, None, "live", now, Some(m)) else {
            return;
        };
        for (tref, _) in self.signal_targets(c, now, |id, _| id != m) {
            self.send_signal(&tref, &json, out);
        }
    }

    /// Sends the coalesced `signal.typing` events that are due.
    pub(crate) fn flush_typing(&mut self, now: u64, out: &mut Effects) {
        for (c, ch, typers) in self.guard.signals.take_due(now) {
            let view = ChannelView::load(self.db.conn(), c, ch).ok().flatten();
            let Some(view) = view else {
                continue;
            };
            // Members looking at the channel, and bots that asked for typing (§8.13).
            let db = self.db.conn();
            let viewing = |id: MemberId, a: &Actor| {
                let looking = self.guard.signals.viewing(c, id) == Some(ch)
                    || (a.member.bot_id.is_some()
                        && crate::repo::bots::wants_event(db, c, id, "signal.typing")
                            .unwrap_or(false));
                looking && view.visible_to(a, now)
            };
            let mode = view.rec.typing;
            if mode == TypingMode::Off {
                continue;
            }
            for (tref, id) in self.signal_targets(c, now, viewing) {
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

    /// Pushable connections of admitted members of `c` that `keep` accepts.
    fn signal_targets(
        &self,
        c: CommunityId,
        now: u64,
        keep: impl Fn(MemberId, &Actor) -> bool,
    ) -> Vec<(TransportRef, MemberId)> {
        let db = self.db.conn();
        self.conns
            .iter()
            .filter(|s| s.pushable(now))
            .filter_map(|s| {
                s.binding
                    .filter(|b| b.0 == c)
                    .map(|b| (s.tref.clone(), b.1))
            })
            .filter(|(_, id)| {
                Actor::load(db, c, *id, now)
                    .ok()
                    .flatten()
                    .is_some_and(|a| a.state().is_admitted() && keep(*id, &a))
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
