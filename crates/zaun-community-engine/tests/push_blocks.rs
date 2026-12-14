//! How many SimpleX messages (each one padded ~16 KB block) a busy channel costs, with and
//! without `push.hold` and `activity.counts` (specification §10.5): three members, the owner
//! posting 50 messages 100 or 50 ms apart, the others viewing another channel or this one.
//!
//! Every text the engine sends is metered after each step, as the host's sender would send
//! it: the frames of one step to one connection packed into as few messages as fit
//! uncompressed (§5.4), and, with a relay round trip, the frames that come while a
//! connection's message is on its way held and packed with the next (`zaun-host`'s lanes).
//! Every client acks what it got after each step, as a prompt client does at least, so the
//! in-flight window never batches anything by itself.
//!
//! `cargo test -p zaun-community-engine --test it push_blocks -- --nocapture` prints the
//! table.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use crate::membership_kit;
use crate::support;

use std::collections::{BTreeMap, HashMap};

use membership_kit::signal;
use serde_json::{Value, json};
use support::{Client, Net, community, ok};
use zaun_community_engine::transport::{Inbound, TransportRef};
use zaun_community_protocol::framing::{FragId, encode, escaped_len};
use zaun_community_protocol::ids::{ChannelId, RequestId};

/// The largest packed body (§5.4), and what each frame adds to it: the application-data
/// message around the frame text (the §5.1 budget leaves exactly this for one).
const PACK: usize = 13_380;
const ELEMENT: usize = PACK - 13_124;
/// Posts.
const POSTS: usize = 50;
/// The engine's clock moves in steps this small, so held pushes go on time.
const STEP_MS: u64 = 10;

/// SimpleX messages per connection, with the lanes of a relay round trip of `rtt` ms (0:
/// none, each step's frames go at once).
struct Meter {
    rtt: u64,
    lanes: HashMap<TransportRef, (u64, Vec<usize>)>,
    blocks: BTreeMap<String, usize>,
}

impl Meter {
    fn new(rtt: u64) -> Self {
        Self {
            rtt,
            lanes: HashMap::new(),
            blocks: BTreeMap::new(),
        }
    }

    /// Meters what the engine sent since the last call, at `now`; leaves it for the clients.
    fn step(&mut self, net: &Net, seen: &mut usize) {
        let now = net.clock_now();
        self.release(now);
        let mut by: BTreeMap<TransportRef, Vec<usize>> = BTreeMap::new();
        for o in &net.transport.sent[*seen..] {
            by.entry(o.to.clone())
                .or_default()
                .push(escaped_len(&o.text) + ELEMENT);
        }
        *seen = net.transport.sent.len();
        for (to, sizes) in by {
            let lane = self.lanes.entry(to.clone()).or_insert((0, Vec::new()));
            if self.rtt > 0 && lane.0 > now {
                lane.1.extend(sizes);
            } else {
                lane.0 = now + self.rtt;
                *self.blocks.entry(to.0).or_default() += packs(&sizes);
            }
        }
    }

    /// The held frames of connections whose message landed by `now`.
    fn release(&mut self, now: u64) {
        for (to, (busy, held)) in &mut self.lanes {
            while !held.is_empty() && *busy <= now {
                *self.blocks.entry(to.0.clone()).or_default() += packs(held);
                held.clear();
                *busy += self.rtt;
            }
        }
    }

    fn total(&self) -> usize {
        self.blocks.values().sum()
    }
}

/// Messages for frames of `sizes`, packed in order.
fn packs(sizes: &[usize]) -> usize {
    let (mut n, mut body) = (0, 0);
    for s in sizes {
        if body == 0 || body + 1 + s > PACK {
            n += 1;
            body = 2 + s;
        } else {
            body += 1 + s;
        }
    }
    n
}

/// One run's world: the clients and what has been metered.
struct World {
    net: Net,
    clients: Vec<Client>,
    meter: Meter,
    seen: usize,
    refused: usize,
}

impl World {
    fn feed(&mut self, who: usize, text: &str) {
        let tref = self.clients[who].tref.clone();
        let frag = FragId::random().unwrap();
        for t in encode(text, self.net.config.text_budget, frag)
            .unwrap()
            .into_messages()
        {
            self.net.feed(Inbound::Text(tref.clone(), t));
            self.meter.step(&self.net, &mut self.seen);
        }
    }

    /// Every client reads what it got and acks it (an ack is not answered).
    fn ack_all(&mut self) {
        for i in 0..self.clients.len() {
            let before = self.clients[i].events.len();
            // Everything left was metered: the index restarts past what the pull took.
            self.clients[i].pull(&mut self.net);
            self.seen = self.net.transport.sent.len();
            for r in self.clients[i].responses.drain(..) {
                if r["ok"] != true {
                    self.refused += 1;
                }
            }
            if self.clients[i].events.len() == before {
                continue;
            }
            let (member, channels) = cursors(&self.clients[i].events);
            let body = json!({ "member": member, "channels": channels });
            let c = &self.clients[i];
            let text = c.envelope(
                "sync.ack",
                RequestId::random().unwrap(),
                c.community,
                None,
                &body,
            );
            self.feed(i, &text);
        }
    }

    fn advance(&mut self, ms: u64) {
        let mut left = ms;
        while left > 0 {
            let d = left.min(STEP_MS);
            self.net.advance(d);
            self.meter.step(&self.net, &mut self.seen);
            self.ack_all();
            left -= d;
        }
    }
}

/// The highest sequence per stream in `events`.
fn cursors(events: &[Value]) -> (u64, Vec<Value>) {
    let mut member = 0;
    let mut channels: BTreeMap<String, u64> = BTreeMap::new();
    for e in events {
        let seq = e["sequence"].as_u64().unwrap_or(0);
        match e["stream"].as_str() {
            Some("member") => member = member.max(seq),
            Some("channel") => {
                let ch = e["channel_id"].as_str().unwrap().to_owned();
                let s = channels.entry(ch).or_insert(0);
                *s = (*s).max(seq);
            }
            _ => {}
        }
    }
    let channels = channels
        .into_iter()
        .map(|(c, s)| json!({ "channel_id": c, "seq": s }))
        .collect();
    (member, channels)
}

/// What the members view: the owner always the posting channel.
#[derive(Clone, Copy)]
enum Views {
    /// Nobody said (a client before tiered push): everyone is sent everything.
    Unknown,
    /// Both members view another channel.
    Elsewhere,
    /// One member views the posting channel, the other another one.
    OneReader,
    /// Both members view the posting channel.
    BothRead,
}

/// The SimpleX messages the host sends for the scenario, per connection: (owner, m0, m1).
fn run(caps: &[&str], views: Views, gap_ms: u64, rtt: u64) -> (usize, Vec<usize>, usize) {
    let mut net = Net::new();
    net.flat_standing();
    let f = community(&mut net, "Blocks", 2);
    let general = f.general;
    let mut clients = vec![f.owner];
    clients.extend(f.members);
    let made = ok(&clients[0].call(
        &mut net,
        "channel.create",
        None,
        json!({ "name": "random", "kind": { "t": "text" } }),
    ));
    let random: ChannelId = serde_json::from_value(made["channel_id"].clone()).unwrap();
    for c in &mut clients {
        let id = Some(c.community.unwrap());
        c.hello_with(&mut net, id, caps);
    }
    let view = |who: usize| match (views, who) {
        (Views::Unknown, _) => None,
        (_, 0) | (Views::OneReader, 1) | (Views::BothRead, _) => Some(json!(general)),
        _ => Some(json!(random)),
    };
    for (i, c) in clients.iter_mut().enumerate() {
        if let Some(v) = view(i) {
            signal(
                &mut net,
                c,
                "signal.presence",
                None,
                json!({ "viewing": v }),
            );
        }
    }
    net.advance(5_000);
    for c in &mut clients {
        c.pull(&mut net);
        c.ack(&mut net);
        c.events.clear();
    }
    net.advance(2_000);
    let seen = net.transport.sent.len();
    let mut w = World {
        net,
        clients,
        meter: Meter::new(rtt),
        seen,
        refused: 0,
    };
    w.ack_all();
    w.meter = Meter::new(rtt);
    for i in 0..POSTS {
        let body = json!({ "content": format!("busy channel, post number {i}") });
        let c = &w.clients[0];
        let text = c.envelope(
            "message.send",
            RequestId::random().unwrap(),
            c.community,
            Some(general),
            &body,
        );
        w.feed(0, &text);
        w.ack_all();
        w.advance(gap_ms);
    }
    w.advance(12_000);
    w.meter.release(u64::MAX);
    let per: Vec<usize> = w
        .clients
        .iter()
        .map(|c| w.meter.blocks.get(&c.tref.0).copied().unwrap_or(0))
        .collect();
    // Every member has every post: pushed, or read when it views the channel.
    for (i, c) in w.clients.iter().enumerate().skip(1) {
        let pushed = c.events_of("message.created").len();
        let notices = c.events_of("channel.activity").len();
        assert!(
            pushed == POSTS || notices > 0,
            "member {i}: {pushed} posts, no notice"
        );
    }
    assert_eq!(w.refused, 0, "a command was refused");
    (
        w.meter.total(),
        per,
        w.clients[1].events_of("channel.activity").len(),
    )
}

const TODAY: &[&str] = &["frag", "ack.prompt"];
const NEW: &[&str] = &["frag", "ack.prompt", "push.hold", "activity.counts"];

#[test]
fn a_busy_channel_costs_fewer_messages_with_held_pushes_and_counted_notices() {
    let scenarios = [
        (Views::Unknown, "nobody says what it views (all pushed)"),
        (Views::Elsewhere, "both members view another channel"),
        (Views::OneReader, "one reads it, one views another"),
        (Views::BothRead, "both members read it"),
    ];
    let mut rows = Vec::new();
    for (gap, rtt) in [(100, 0), (100, 100), (50, 0), (50, 100)] {
        for (views, what) in scenarios {
            let before = run(TODAY, views, gap, rtt);
            let after = run(NEW, views, gap, rtt);
            match views {
                Views::Unknown | Views::Elsewhere => assert!(after.0 <= before.0),
                Views::OneReader | Views::BothRead => assert!(after.0 < before.0),
            }
            rows.push((gap, rtt, what, before, after));
        }
    }
    eprintln!("\n{POSTS} posts; SimpleX messages the host sent, today -> with both capabilities:");
    eprintln!("(per connection: owner, m0, m1; m0's channel.activity count)");
    for (gap, rtt, what, b, a) in rows {
        eprintln!(
            "  every {gap:>3} ms, rtt {rtt:>3} ms  {what:<40} {:>4} -> {:>4}   {:?} -> {:?}   notices {} -> {}",
            b.0, a.0, b.1, a.1, b.2, a.2
        );
    }
}
