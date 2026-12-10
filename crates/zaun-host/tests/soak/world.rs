//! The world under test (relay forwarders, the host, the clients) and its main loop's plumbing:
//! pumping every client and folding what they got into the ledger and the findings.

use std::path::PathBuf;

use serde_json::{Value, json};
use zaun_community_protocol::client::member::{self as member_kit, InvitePayload};
use zaun_community_protocol::client::owner::{self, HostInfo};
use zaun_community_protocol::client::{Dialled, ExpectedHost, SessionConfig, SessionState};
use zaun_community_protocol::crypto::{self, SecretKey};
use zaun_community_protocol::ids::CommunityId;

use super::bots::Bots;
use super::config::Config;
use super::host::HostCtl;
use super::jobs::Job;
use super::ledger::Ledger;
use super::member::{Got, Member, Tag};
use super::net::{Proxy, relay_socket};
use super::report::Findings;
use super::util::{Log, Rng, now_ms, sleep_ms, subdir};
use crate::e2e::flow::session;
use crate::e2e::peer::Peer;

/// A channel the workload uses.
#[derive(Debug, Clone)]
pub struct Chan {
    pub name: String,
    pub id: String,
}

/// A disruption whose recovery is checked: every client online at `until` must be ready by
/// `until + recover_secs`, with a welcome after `until` when `rehello`.
#[derive(Debug, Clone)]
pub struct Recovery {
    pub what: String,
    pub until: u64,
    pub rehello: bool,
    pub checked: bool,
    /// Only this client was disrupted.
    pub only: Option<usize>,
}

pub struct World {
    pub cfg: Config,
    pub log: Log,
    pub run: PathBuf,
    pub rng: Rng,
    pub relay_socket: std::net::SocketAddr,
    pub host_proxy: Proxy,
    pub host: HostCtl,
    pub host_up: bool,
    pub address: String,
    pub host_info: HostInfo,
    pub community: CommunityId,
    pub members: Vec<Member>,
    pub link: Option<InvitePayload>,
    /// Chatter channels.
    pub chans: Vec<Chan>,
    /// Channels the bots use (by name), not chatter.
    pub extra: Vec<Chan>,
    pub voice: Option<Chan>,
    pub role: Option<String>,
    pub ledger: Ledger,
    pub f: Findings,
    pub bots: Bots,
    pub jobs: Vec<Job>,
    /// Until when latency samples count as taken during a disruption.
    pub disrupted_until: u64,
    pub recoveries: Vec<Recovery>,
    /// Resource samples: (ms, host start number, rss KiB, threads, fds).
    pub resources: Vec<(u64, u32, u64, u64, u64)>,
    /// Requests already reported stuck (member, request kind, sent at).
    pub stuck_reported: std::collections::HashSet<(usize, u64)>,
    pub passersby: u32,
    /// Error answers by command and code.
    pub errors: std::collections::BTreeMap<String, u64>,
    pub gaps: u64,
}

/// Wall-clock ms.
pub fn t() -> u64 {
    now_ms()
}

impl World {
    /// Starts the forwarders and the host, creates the community and lets the clients join.
    pub fn new(cfg: Config) -> Self {
        let run = cfg.out.clone();
        let log = Log::new(&run.join("soak.log"));
        let mut rng = Rng::new(cfg.seed);
        log.line(format!(
            "seed {} mode {} for {} s, {} clients, relay {}, files {}",
            cfg.seed,
            cfg.mode,
            cfg.secs,
            cfg.clients,
            cfg.smp,
            cfg.xftp.as_deref().unwrap_or("off")
        ));
        let relay_socket = relay_socket(&cfg.smp);
        let host_proxy = Proxy::start(relay_socket);
        let root = owner::generate_root_key().unwrap();
        let recovery = owner::generate_recovery_key().unwrap();
        let next = crypto::next_root_hash(&recovery.public_key());
        let community = crypto::community_id(&root.public_key(), &next);
        let first_bin = cfg
            .from
            .as_ref()
            .map_or(cfg.host_bin.clone(), |(b, _)| b.clone());
        let host = HostCtl::init(
            &first_bin,
            &run,
            &host_proxy.address(&cfg.smp),
            cfg.xftp.as_deref(),
            community,
        );
        log.line(format!("host binary: {}", host.version()));
        let (_, host_key) = host.id();
        let mut w = Self {
            rng: rng.fork(),
            log,
            run: run.clone(),
            relay_socket,
            host_proxy,
            host,
            host_up: false,
            address: String::new(),
            host_info: HostInfo::new(host_key.clone(), Vec::new()),
            community,
            members: Vec::new(),
            link: None,
            chans: Vec::new(),
            extra: Vec::new(),
            voice: None,
            role: None,
            ledger: Ledger::default(),
            f: Findings {
                start_ms: now_ms(),
                ..Findings::default()
            },
            bots: Bots::default(),
            jobs: Vec::new(),
            disrupted_until: 0,
            recoveries: Vec::new(),
            resources: Vec::new(),
            stuck_reported: Default::default(),
            passersby: 0,
            errors: Default::default(),
            gaps: 0,
            cfg,
        };
        w.start_host("first start");
        w.host_info = HostInfo::new(host_key.clone(), vec![w.address.clone()]);

        // The owner: connect, hello, genesis and delegation for the host key, create.
        let mut expected = SessionConfig::new(ExpectedHost::Key(host_key), None);
        expected.dialled = Dialled::Address(w.address.clone());
        let owner_key = member_kit::generate_member_key().unwrap();
        let owner = w.new_peer("owner", session(expected));
        w.members.push(owner);
        let address = w.address.clone();
        w.members[0].peer.connect(&address);
        w.hello(0);
        let general = w.create(&root, &recovery, &owner_key);
        w.chans.push(Chan {
            name: "general".into(),
            id: general,
        });
        let link = w.invite();
        for i in 1..w.cfg.clients {
            let name: &'static str = Box::leak(format!("m{i}").into_boxed_str());
            let mut m = w.new_peer(name, session(link.session_config()));
            m.peer.connect(&link.host_address);
            m.core = true;
            w.members.push(m);
            w.redeem(i, &link);
        }
        w.link = Some(link);
        w.log.line(format!("{} clients joined", w.members.len()));
        w
    }

    /// A client on its own store, behind its own forwarder.
    pub fn new_peer(
        &mut self,
        name: &'static str,
        s: zaun_community_protocol::client::Session,
    ) -> Member {
        let proxy = Proxy::start(self.relay_socket);
        let dir = subdir(&self.run, "clients").join(name);
        let xftp = self.cfg.xftp.clone();
        let peer = Peer::start_with(name, dir, &proxy.address(&self.cfg.smp), xftp.as_deref(), s);
        Member {
            idx: self.members.len(),
            name,
            peer,
            proxy,
            community: self.community,
            member_id: String::new(),
            online: true,
            core: true,
            pending: Default::default(),
            unready_since: Some(now_ms()),
            welcomes: Vec::new(),
            frames_in: 0,
            frames_out: 0,
        }
    }

    /// Starts the host process; records a failure (and retries once) when it does not come up.
    pub fn start_host(&mut self, why: &str) {
        for attempt in 0..2 {
            match self.host.start(120) {
                Ok((address, ms)) => {
                    if !self.address.is_empty() && address != self.address {
                        self.f.fail(
                            "host.up",
                            format!(
                                "the host address changed at {why} (start {})",
                                self.host.starts
                            ),
                        );
                    }
                    self.address = address;
                    self.host_up = true;
                    self.f.pass("host.up");
                    self.event(format!(
                        "host started ({why}, start {}, {ms} ms, {})",
                        self.host.starts,
                        self.host.version()
                    ));
                    return;
                }
                Err(e) => {
                    self.f.fail(
                        "host.up",
                        format!("start {} ({why}, attempt {attempt}): {e}", self.host.starts),
                    );
                    sleep_ms(2_000);
                }
            }
        }
        panic!("the host did not start ({why}); see {}", self.run.display());
    }

    /// A line in the log and the report's timeline.
    pub fn event(&mut self, what: impl Into<String>) {
        let what = what.into();
        self.log.line(&what);
        self.f.timeline.push((self.log.t(), what));
    }

    pub fn calm(&self) -> bool {
        now_ms() > self.disrupted_until
    }

    /// Marks a disruption: latency is not "calm" until it settles, and recovery is checked.
    pub fn disrupted(&mut self, what: &str, rehello: bool) {
        let now = now_ms();
        self.disrupted_until = now + 60_000;
        self.recoveries.push(Recovery {
            what: what.to_owned(),
            until: now,
            rehello,
            checked: false,
            only: None,
        });
    }

    /// A disruption of one client only, which must say hello again.
    pub fn disrupted_one(&mut self, what: &str, i: usize) {
        self.disrupted(what, true);
        if let Some(r) = self.recoveries.last_mut() {
            r.only = Some(i);
        }
    }

    /// Pumps every client once and folds in what came.
    pub fn pump(&mut self) {
        for i in 0..self.members.len() {
            let got = self.members[i].pump();
            for g in got {
                self.process(i, g);
            }
        }
    }

    /// Pumps until `done` holds or `secs` pass; true when it held.
    pub fn wait_until(&mut self, secs: u64, mut done: impl FnMut(&mut Self) -> bool) -> bool {
        let deadline = now_ms() + secs * 1000;
        loop {
            self.pump();
            self.tick_jobs();
            if done(self) {
                return true;
            }
            if now_ms() >= deadline {
                return false;
            }
            sleep_ms(10);
        }
    }

    /// Pumps for `ms`.
    pub fn idle(&mut self, ms: u64) {
        let until = now_ms() + ms;
        self.wait_until(ms / 1000 + 1, |_| now_ms() >= until);
    }

    fn process(&mut self, i: usize, g: Got) {
        let calm = self.calm();
        match g {
            Got::Answer {
                kind,
                tag,
                sent,
                at,
                result,
            } => {
                self.ledger.latency(kind, at.saturating_sub(sent), calm);
                if let Err(e) = &result {
                    let code = e["code"].as_str().unwrap_or("?");
                    *self.errors.entry(format!("{kind} {code}")).or_default() += 1;
                }
                match tag {
                    Tag::Post(m) => self.ledger.posted(m, &result),
                    Tag::Edit(m) if result.is_err() => self.ledger.msgs[m].edited_to = None,
                    Tag::Delete(m) if result.is_err() => {
                        let gone = result
                            .as_ref()
                            .err()
                            .is_some_and(|e| e["code"] == "NOT_FOUND");
                        if !gone {
                            self.ledger.msgs[m].deleted_by_test = false;
                        }
                    }
                    Tag::Job(j) => self.job_answer(j, i, result),
                    Tag::History(_)
                    | Tag::Probe(_)
                    | Tag::None
                    | Tag::Edit(_)
                    | Tag::Delete(_)
                    | Tag::React(..) => {}
                }
            }
            Got::Event(ev) => {
                let name = self.members[i].name;
                self.ledger.saw(
                    i,
                    &ev.kind,
                    ev.channel.as_deref().filter(|_| ev.channel_seq),
                    ev.seq,
                    &ev.body,
                    ev.at,
                    calm,
                    &mut self.f,
                    name,
                );
                if i == 0 {
                    self.owner_event(&ev);
                }
                self.job_event(i, &ev);
            }
            Got::Welcome(_) => {}
            Got::Rejected(why) => {
                let name = self.members[i].name;
                self.f
                    .fail("recover.ready", format!("{name}: welcome rejected: {why}"));
            }
            Got::Gap(_) => self.gaps += 1,
            Got::Resync(what) => {
                let name = self.members[i].name;
                *self
                    .errors
                    .entry("client resync required".into())
                    .or_default() += 1;
                self.f
                    .notes
                    .push(format!("{name}: resync required ({what})"));
            }
        }
    }

    /// What only the owner's view is used for: deletions, bots' messages, joins.
    fn owner_event(&mut self, ev: &super::member::Ev) {
        let body = &ev.body;
        match ev.kind.as_str() {
            "message.created" => {
                let author = body["author_id"].as_str().unwrap_or_default().to_owned();
                let content = body["content"].as_str().unwrap_or_default().to_owned();
                if !self.ledger.by_content.contains_key(&content) {
                    let id = body["message_id"].as_str().unwrap_or_default().to_owned();
                    self.ledger
                        .foreign
                        .entry(id)
                        .or_insert(super::ledger::Foreign {
                            channel: ev.channel.clone().unwrap_or_default(),
                            author,
                            content,
                            components: body["components"].clone(),
                            at: ev.at,
                            deleted: false,
                        });
                }
            }
            "message.updated" => {
                let id = body["message_id"].as_str().unwrap_or_default();
                if let Some(fm) = self.ledger.foreign.get_mut(id) {
                    fm.content = body["content"].as_str().unwrap_or_default().to_owned();
                    if !body["components"].is_null() {
                        fm.components = body["components"].clone();
                    }
                }
            }
            "message.deleted" => {
                let id = body["message_id"].as_str().unwrap_or_default().to_owned();
                self.deleted(&id, ev.actor.clone());
            }
            "messages.bulk_deleted" => {
                for id in body["message_ids"].as_array().into_iter().flatten() {
                    let id = id.as_str().unwrap_or_default().to_owned();
                    self.deleted(&id, ev.actor.clone());
                }
            }
            "channel.created" => {
                if let Some(actor) = ev.actor.clone()
                    && self.ledger.bot_members.contains(&actor)
                {
                    let id = body["channel"]["channel_id"]
                        .as_str()
                        .or_else(|| body["channel_id"].as_str())
                        .unwrap_or_default()
                        .to_owned();
                    self.ledger.bot_channels.push((id, actor, ev.at));
                }
            }
            "channel.updated" => {
                if ev
                    .actor
                    .as_ref()
                    .is_some_and(|a| self.ledger.bot_members.contains(a))
                {
                    let id = body["channel"]["channel_id"]
                        .as_str()
                        .or_else(|| body["channel_id"].as_str())
                        .unwrap_or_default()
                        .to_owned();
                    self.ledger.bot_channel_updates.push((id, ev.at));
                }
            }
            "member.joined" => {
                let id = body["member"]["member_id"]
                    .as_str()
                    .or_else(|| body["member_id"].as_str())
                    .unwrap_or_default()
                    .to_owned();
                self.ledger.joined.push((id, ev.at));
            }
            _ => {}
        }
    }

    fn deleted(&mut self, id: &str, actor: Option<String>) {
        self.ledger.deleted.insert(id.to_owned(), actor.clone());
        if let Some(fm) = self.ledger.foreign.get_mut(id) {
            fm.deleted = true;
            return;
        }
        let Some(&m) = self.ledger.by_id.get(id) else {
            return;
        };
        let msg = &self.ledger.msgs[m];
        let by_bot = actor
            .as_ref()
            .is_some_and(|a| self.ledger.bot_members.contains(a));
        let who = actor.as_deref().map_or("the host".to_owned(), |a| {
            if by_bot {
                format!("bot {a}")
            } else {
                format!("member {a}")
            }
        });
        if msg.deleted_by_test || msg.expect_bot_delete {
            self.f.pass("delete.unexpected");
            if msg.expect_bot_delete {
                self.f.pass("counting.kept");
            }
            return;
        }
        let what = format!(
            "message {id} ({:?}, posted {} s into the run, channel_seq {:?}) deleted by {who}",
            msg.content,
            msg.sent_at.saturating_sub(self.log_start()) / 1000,
            msg.seq
        );
        if msg.counting {
            self.f.fail(
                "counting.kept",
                format!("a counted number was deleted: {what}"),
            );
        }
        self.f.fail("delete.unexpected", what);
    }

    pub fn log_start(&self) -> u64 {
        now_ms() - (self.log.t() * 1000.0) as u64
    }

    /// `session.hello` on client `i` and wait (≤ 120 s) for the verified welcome.
    pub fn hello(&mut self, i: usize) {
        let now = self.members[i].peer.now();
        self.members[i].peer.session.hello(now).unwrap();
        self.members[i].peer.flush();
        let ok = self.wait_until(120, |w| w.members[i].ready());
        assert!(ok, "{}: no welcome in 120 s", self.members[i].name);
    }

    /// Sends and waits (≤ `secs`) for the answer.
    pub fn call(
        &mut self,
        i: usize,
        kind: &'static str,
        body: Value,
        channel: Option<&str>,
        secs: u64,
    ) -> Result<Value, String> {
        let tag_id = self.ledger.token();
        let id = self.members[i].send(kind, body, channel, Tag::Probe(tag_id))?;
        let mut answer = None;
        // Answers come through `process`; catch this one by watching the pending map.
        let deadline = now_ms() + secs * 1000;
        while now_ms() < deadline {
            let got = self.members[i].pump();
            for g in got {
                if let Got::Answer {
                    tag: Tag::Probe(t),
                    result,
                    kind: k,
                    sent,
                    at,
                } = &g
                    && *t == tag_id
                {
                    self.ledger
                        .latency(k, at.saturating_sub(*sent), self.calm());
                    answer = Some(result.clone());
                    continue;
                }
                self.process(i, g);
            }
            if answer.is_some() {
                break;
            }
            for j in 0..self.members.len() {
                if j != i {
                    let got = self.members[j].pump();
                    for g in got {
                        self.process(j, g);
                    }
                }
            }
            sleep_ms(10);
        }
        let _ = id;
        match answer {
            Some(Ok(v)) => Ok(v),
            Some(Err(e)) => Err(format!("{kind}: {e}")),
            None => Err(format!("{kind}: no answer in {secs} s")),
        }
    }

    fn create(&mut self, root: &SecretKey, recovery: &SecretKey, key: &SecretKey) -> String {
        let challenge = self.members[0].peer.session.host_challenge().unwrap();
        let content = owner::DescriptorContent::new("Zaun soak");
        let (rec, key_pk) = (recovery.public_key(), key.public_key());
        let genesis =
            owner::genesis(root, &rec, &key_pk, content, &self.host_info, now_ms()).unwrap();
        let body = owner::create_body(&genesis, key, challenge, "Owner", now_ms()).unwrap();
        let body = serde_json::to_value(&body).unwrap();
        let created = self
            .call(0, "community.create", body, None, 120)
            .expect("community.create");
        self.members[0].member_id = created["member"]["member_id"]
            .as_str()
            .or_else(|| created["member_id"].as_str())
            .unwrap_or_default()
            .to_owned();
        created["cursors"]["channels"][0]["channel_id"]
            .as_str()
            .unwrap()
            .to_owned()
    }

    pub fn invite(&mut self) -> InvitePayload {
        let created = self
            .call(
                0,
                "invite.create",
                json!({"max_uses": 0, "expires_in_s": null}),
                None,
                60,
            )
            .expect("invite.create");
        InvitePayload::parse(created["link"].as_str().unwrap()).unwrap()
    }

    /// Hello and `invite.redeem` on a connected client; records its member id.
    pub fn redeem(&mut self, i: usize, link: &InvitePayload) {
        self.hello(i);
        let key = member_kit::generate_member_key().unwrap();
        let challenge = self.members[i].peer.session.host_challenge().unwrap();
        let name = self.members[i].name;
        let body = member_kit::redeem_body(link, &key, challenge, name, now_ms()).unwrap();
        let body = serde_json::to_value(&body).unwrap();
        let admitted = self
            .call(i, "invite.redeem", body, None, 120)
            .unwrap_or_else(|e| panic!("{name}: redeem: {e}"));
        self.members[i].member_id = admitted["member_id"].as_str().unwrap().to_owned();
    }

    /// Whether client `i`'s session is waiting for a welcome.
    pub fn awaiting(&self, i: usize) -> bool {
        self.members[i].peer.session.state() == &SessionState::AwaitingWelcome
    }
}
