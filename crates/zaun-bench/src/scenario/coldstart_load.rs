//! One member's first load after an app restart, step by step, as zaun-client and zaun-web
//! run it: each step's sequential exchanges ("rounds": what costs a relay round trip each),
//! requests, the host's transport messages and bytes to the member, and engine time.

use crate::prelude::*;

use std::collections::BTreeSet;

use zaun_community_engine::transport::Inbound;
use zaun_community_protocol::client::{Dialled, ExpectedHost, Session, SessionConfig};
use zaun_community_protocol::command::sync::{PageCursor, Snapshot, SnapshotPage, SnapshotPart};
use zaun_community_protocol::command::{Body, app, bot, member, message, presence};
use zaun_community_protocol::ids::{ChannelId, MemberId, RequestId};
use zaun_community_protocol::json::SignedJson;

/// `member.list` page zaun-client asks for (`fetch_members`).
const MEMBER_PAGE: u32 = 100;
/// Waits for one exchange's answers before the run fails.
const WAITS_MAX: usize = 600;
/// Presences per `presence.list` page in the lazy load.
const PRESENCE_PAGE: u32 = 200;
/// The newest messages a channel view loads first (zaun-web's `loadChannel`).
const HISTORY_PAGE: u32 = 50;

/// One step's totals.
#[derive(Debug, Default, Clone)]
pub struct Step {
    /// The step's name.
    pub name: &'static str,
    /// Sequential exchanges (each one relay round trip or more).
    pub rounds: u64,
    /// Requests sent.
    pub requests: u64,
    /// Transport messages and bytes from the host to the member.
    pub got: (u64, u64),
    /// Transport messages and bytes from the member to the host.
    pub sent: (u64, u64),
    /// Engine time, ns.
    pub engine_ns: u64,
    /// Simulated time spent waiting out refusals (rate limits) and acks, ms.
    pub waited_ms: u64,
}

/// The measured member's load: its node, the channel it opens, the pair it holds.
pub struct Load<'a> {
    /// The simulation.
    pub sim: &'a mut Sim,
    /// The member's node.
    pub node: usize,
    /// The channel the app opens first.
    pub open: ChannelId,
    /// The channels' heads, as the member's persisted cursors hold them.
    pub heads: Vec<(ChannelId, u64)>,
    /// The verified descriptor and delegation the client holds.
    pub pair: Option<(SignedJson, SignedJson)>,
    /// Steps measured so far.
    pub steps: Vec<Step>,
}

impl Load<'_> {
    /// Runs `f` as one exchange of step `name` (merged into the last step of that name).
    fn round(
        &mut self,
        name: &'static str,
        f: impl FnOnce(&mut Session, u64) -> Result<Vec<RequestId>>,
    ) -> Result<Vec<RequestId>> {
        self.exchange(name, false, f)
    }

    /// [`Self::round`]; with `open`, the connection opens first (a new session's hello).
    fn exchange(
        &mut self,
        name: &'static str,
        open: bool,
        f: impl FnOnce(&mut Session, u64) -> Result<Vec<RequestId>>,
    ) -> Result<Vec<RequestId>> {
        let i = self.node;
        let (got, sent) = (self.sim.nodes[i].got, self.sim.nodes[i].sent);
        let before = self.sim.meter.total.ns;
        let now = self.sim.now();
        let session = self.sim.nodes[i]
            .session
            .as_mut()
            .ok_or("the member is offline")?;
        let ids = f(session, now)?;
        if open {
            let tref = self.sim.nodes[i].tref.clone();
            self.sim.input(Inbound::Opened(tref));
        }
        self.sim.mark(i);
        self.sim.pump();
        let start = self.sim.now();
        let waits = if name.contains("pipelined") {
            0
        } else {
            WAITS_MAX
        };
        for _ in 0..waits {
            let answered = |r: &RequestId| {
                self.sim.nodes[i]
                    .responses
                    .iter()
                    .any(|x| x.request_id == *r)
            };
            if ids.iter().all(answered) {
                break;
            }
            // Refused for now, or the host waits for an ack: the session resends or acks
            // when its timers say, in simulated time.
            let at = self.sim.nodes[i]
                .retry_at
                .take()
                .unwrap_or(self.sim.now() + 1_000);
            self.sim
                .clock
                .advance(at.saturating_sub(self.sim.now()).max(1));
            self.sim.tick();
            crate::simulation::online::poll(self.sim, &[i]);
        }
        let waited = self.sim.now() - start;
        let (g, o) = (self.sim.nodes[i].got, self.sim.nodes[i].sent);
        let engine = self.sim.meter.total.ns - before;
        let step = self.step(name);
        step.rounds += 1;
        step.requests += ids.len() as u64;
        step.got.0 += g.0 - got.0;
        step.got.1 += g.1 - got.1;
        step.sent.0 += o.0 - sent.0;
        step.sent.1 += o.1 - sent.1;
        step.engine_ns += engine;
        step.waited_ms += waited;
        Ok(ids)
    }

    fn step(&mut self, name: &'static str) -> &mut Step {
        if self.steps.last().is_none_or(|s| s.name != name) {
            self.steps.push(Step {
                name,
                ..Step::default()
            });
        }
        let last = self.steps.len() - 1;
        &mut self.steps[last]
    }

    /// The response body of `rid`, decoded.
    fn answer<B: Body>(&mut self, rid: RequestId) -> Result<B::Response>
    where
        B::Response: serde::de::DeserializeOwned,
    {
        let r = self.sim.response(self.node, rid)?;
        r.decode::<B>()
            .map_err(|e| format!("{}: {e:?}", B::NAME).into())
    }

    /// Hello with the snapshot pipelined behind it, then each part's further pages, then
    /// `sync.resume` from the persisted cursors (§6.3). Returns the snapshot's channels.
    ///
    /// # Errors
    /// Any failed exchange.
    pub fn connect(&mut self) -> Result<usize> {
        let sim = &mut *self.sim;
        let i = self.node;
        sim.disconnect(i);
        let mut config = SessionConfig::new(ExpectedHost::Key(sim.host_key.clone()), sim.community);
        config.binding = sim.nodes[i].binding;
        config.dialled = Dialled::Local;
        config.text_budget = sim.budget;
        config.held_pair.clone_from(&self.pair);
        let mut session = Session::new(config);
        session.cursors_mut().set_member(sim.nodes[i].member_seq);
        for (ch, head) in &self.heads {
            session.cursors_mut().set_channel(*ch, *head);
        }
        sim.nodes[i].session = Some(session);
        let parts = [
            SnapshotPart::Community,
            SnapshotPart::Roles,
            SnapshotPart::Channels,
            SnapshotPart::Expressions,
        ];
        let ids = self.exchange("1 hello + snapshot", true, |s, now| {
            s.hello(now)?;
            let mut ids = Vec::new();
            for part in parts {
                ids.push(s.send_behind_hello(&snapshot(part, None), now)?);
            }
            Ok(ids)
        })?;
        let mut channels = 0;
        let mut pending: Vec<(SnapshotPart, RequestId)> = parts.into_iter().zip(ids).collect();
        while !pending.is_empty() {
            let mut more: Vec<(SnapshotPart, PageCursor)> = Vec::new();
            for (part, rid) in pending {
                let page: SnapshotPage = self.answer::<Snapshot>(rid)?;
                if part == SnapshotPart::Channels {
                    channels += page.items.len();
                }
                if let Some(next) = page.next {
                    more.push((part, next));
                }
            }
            if more.is_empty() {
                break;
            }
            let c = self.sim.community;
            let ids = self.round("1 hello + snapshot", |s, now| {
                more.iter()
                    .map(|(p, after)| Ok(s.send(&snapshot(*p, Some(*after)), c, None, now)?))
                    .collect()
            })?;
            pending = more.into_iter().map(|(p, _)| p).zip(ids).collect();
        }
        // zaun-client pipelines the resume behind the hello and sends the view without
        // waiting: neither costs a round of its own.
        self.round("2 resume + viewing (pipelined)", |s, now| {
            Ok(s.resume_request(now)?)
        })?;
        let open = self.open;
        self.round("2 resume + viewing (pipelined)", |s, now| {
            s.set_viewing(Some(open), now)?;
            Ok(Vec::new())
        })?;
        self.step("2 resume + viewing (pipelined)").rounds = 0;
        Ok(channels)
    }

    /// After `ready`: bots' commands and cards, presences, and the open channel's newest
    /// page, in one exchange. Returns the authors of that page.
    ///
    /// # Errors
    /// Any failed exchange.
    pub fn ready(&mut self) -> Result<BTreeSet<MemberId>> {
        let (open, c) = (self.open, self.sim.community);
        let ids = self.round("3 ready: history, presences, apps", |s, now| {
            Ok(vec![
                s.send(
                    &message::History {
                        before: None,
                        after: None,
                        limit: HISTORY_PAGE,
                    },
                    c,
                    Some(open),
                    now,
                )?,
                s.send(&presence::List::default(), c, None, now)?,
                s.send(&app::List {}, c, None, now)?,
                s.send(&bot::List {}, c, None, now)?,
            ])
        })?;
        let page = self.answer::<message::History>(ids[0])?;
        self.answer::<presence::List>(ids[1])?;
        Ok(page.messages.iter().map(|m| m.author_id).collect())
    }

    /// zaun-web's `fetchMembers` on `ready`: every member, a page at a time. Returns how
    /// many.
    ///
    /// # Errors
    /// Any failed exchange.
    pub fn all_members(&mut self) -> Result<usize> {
        let (mut after, mut total, c) = (None, 0, self.sim.community);
        loop {
            let body = member::List {
                after,
                limit: MEMBER_PAGE,
                ..member::List::default()
            };
            let ids = self.round("4 member.list, every page", |s, now| {
                Ok(vec![s.send(&body, c, None, now)?])
            })?;
            let page = self.answer::<member::List>(ids[0])?;
            total += page.members.len();
            match page.next {
                Some(n) => after = Some(n),
                None => return Ok(total),
            }
        }
    }

    /// After `ready`, the lazy way (`members.lazy`): the open channel's newest page, the
    /// first page of presences with their members, and the apps in one exchange; then the
    /// page's authors not yet known (`member.get_many`) and the further presence pages, one
    /// exchange each. Returns how many members it loaded.
    ///
    /// # Errors
    /// Any failed exchange.
    pub fn lazy_ready(&mut self) -> Result<usize> {
        let (open, c) = (self.open, self.sim.community);
        let page_of = |after| presence::List {
            after,
            limit: Some(PRESENCE_PAGE),
            members: true,
        };
        let ids = self.round("3 ready: history, presences + members, apps", |s, now| {
            Ok(vec![
                s.send(
                    &message::History {
                        before: None,
                        after: None,
                        limit: HISTORY_PAGE,
                    },
                    c,
                    Some(open),
                    now,
                )?,
                s.send(&page_of(None), c, None, now)?,
                s.send(&app::List {}, c, None, now)?,
                s.send(&bot::List {}, c, None, now)?,
            ])
        })?;
        let history = self.answer::<message::History>(ids[0])?;
        let mut page = self.answer::<presence::List>(ids[1])?;
        let mut known: BTreeSet<MemberId> = page.members.iter().map(|m| m.member_id).collect();
        let authors: Vec<MemberId> = history
            .messages
            .iter()
            .map(|m| m.author_id)
            .collect::<BTreeSet<_>>()
            .into_iter()
            .filter(|a| !known.contains(a))
            .collect();
        // The authors first: they are on screen; the presence pages fill the member list.
        if !authors.is_empty() {
            let body = member::GetMany {
                member_ids: authors,
            };
            let ids = self.round("4 unknown authors (member.get_many)", |s, now| {
                Ok(vec![s.send(&body, c, None, now)?])
            })?;
            let got = self.answer::<member::GetMany>(ids[0])?;
            known.extend(got.members.iter().map(|m| m.member_id));
        }
        while let Some(next) = page.next {
            let ids = self.round("5 further presence pages", |s, now| {
                Ok(vec![s.send(&page_of(Some(next)), c, None, now)?])
            })?;
            page = self.answer::<presence::List>(ids[0])?;
            known.extend(page.members.iter().map(|m| m.member_id));
        }
        Ok(known.len())
    }
}

fn snapshot(part: SnapshotPart, after: Option<PageCursor>) -> Snapshot {
    Snapshot {
        part,
        after,
        limit: None,
        rev: None,
    }
}
