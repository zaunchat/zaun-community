//! The engine over a [`MemoryTransport`], driven by simulated members, with every engine
//! call timed.

use crate::prelude::*;

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;

use tempfile::TempDir;
use zaun_community_engine::clock::{Clock, ManualClock};
use zaun_community_engine::transport::{Effects, Inbound, MemoryTransport, TransportRef};
use zaun_community_engine::{CreationPolicy, Engine, EngineConfig};
use zaun_community_protocol::crypto::SecretKey;
use zaun_community_protocol::ids::{ChannelId, CommunityId};
use zaun_community_protocol::keys::PublicKey;

use crate::measure::stats::{Meter, kind_of};
use crate::simulation::route::label;

/// 2026-11-24T00:00:00Z: the simulated clock's start.
pub const T0: u64 = 1_795_478_400_000;

/// Simulated time between two members reconnecting, ms: a storm of a thousand members per
/// second, below the host-wide command limit (§12). It is above the host-wide `sync` limit
/// (300 per second): refused resumes wait out their `retry_after_ms` (`Sim::reconnect`).
pub const RECONNECT_GAP_MS: u64 = 1;

/// The engine, its database, the members and the measurements of the current phase.
#[derive(Debug)]
pub struct Sim {
    /// The engine under test.
    pub engine: Engine,
    /// The engine's (simulated) clock.
    pub clock: Arc<ManualClock>,
    /// What the engine sent, until routed to the sessions.
    pub transport: MemoryTransport,
    /// `host.db`.
    pub db_path: PathBuf,
    _dir: TempDir,
    /// The host's per-message text budget.
    pub budget: usize,
    /// The host key, as the owner learns it out of band.
    pub host_key: PublicKey,
    /// The host's keys and configuration, to reopen the engine ([`Sim::restart`]).
    secret: zaun_community_engine::HostKeys,
    config: EngineConfig,
    /// Index 0 is the owner.
    pub nodes: Vec<Node>,
    pub(crate) index: HashMap<TransportRef, usize>,
    pub(crate) dirty: Vec<usize>,
    /// The command type of each connection's fragmented envelope in progress.
    frag_kind: HashMap<TransportRef, &'static str>,
    /// Measurements since the last [`Sim::take_meter`].
    pub meter: Meter,
    /// The community, once created.
    pub community: Option<CommunityId>,
    /// Its text channel, once created.
    pub general: Option<ChannelId>,
}

impl Sim {
    /// A fresh engine on a new `host.db` in a temporary directory (under `TMPDIR`).
    ///
    /// # Errors
    /// I/O, RNG or engine errors.
    pub fn new() -> Result<Self> {
        let dir = tempfile::tempdir()?;
        let db_path = dir.path().join("host.db");
        let key = zaun_community_engine::HostKeys {
            host: SecretKey::generate()?,
            secret: zaun_community_engine::HostSecret::generate()?,
        };
        let host_key = key.host.public_key();
        let config = EngineConfig {
            creation: CreationPolicy::Open,
            ..EngineConfig::default()
        };
        let budget = config.text_budget;
        let clock = Arc::new(ManualClock::new(T0));
        let mut engine = Engine::open(&db_path, key.clone(), config.clone(), clock.clone())?;
        bench_standing(&mut engine);
        Ok(Self {
            engine,
            clock,
            transport: MemoryTransport::default(),
            db_path,
            _dir: dir,
            budget,
            host_key,
            secret: key,
            config,
            nodes: Vec::new(),
            index: HashMap::new(),
            dirty: Vec::new(),
            frag_kind: HashMap::new(),
            meter: Meter::default(),
            community: None,
            general: None,
        })
    }

    /// The simulated time.
    #[must_use]
    pub fn now(&self) -> u64 {
        self.clock.now_ms()
    }

    /// Adds an offline node; returns its index.
    pub fn add_node(&mut self, name: String) -> usize {
        let i = self.nodes.len();
        let node = Node::new(name);
        self.index.insert(node.tref.clone(), i);
        self.nodes.push(node);
        i
    }

    /// Returns the measurements so far and starts new ones.
    pub fn take_meter(&mut self) -> Meter {
        std::mem::take(&mut self.meter)
    }

    /// Drops the engine and opens `host.db` again, as a host restart does; returns the
    /// nanoseconds `Engine::open` took. Every session is dropped (members reconnect later).
    ///
    /// # Errors
    /// Engine errors.
    pub fn restart(&mut self) -> Result<u64> {
        for i in 0..self.nodes.len() {
            let general = self.general;
            self.nodes[i].go_offline(general);
        }
        self.transport = MemoryTransport::default();
        // The old engine closes its connection to `host.db` (the last one, so SQLite
        // checkpoints the log) before the new one opens, as when the process restarts: it
        // is swapped for a stand-in on a scratch database first.
        let scratch = self._dir.path().join("scratch.db");
        let stand_in = Engine::open(
            &scratch,
            self.secret.clone(),
            self.config.clone(),
            self.clock.clone(),
        )?;
        drop(std::mem::replace(&mut self.engine, stand_in));
        let sw = Stopwatch::start();
        let reopened = Engine::open(
            &self.db_path,
            self.secret.clone(),
            self.config.clone(),
            self.clock.clone(),
        )?;
        let ns = sw.ns();
        self.engine = reopened;
        bench_standing(&mut self.engine);
        Ok(ns)
    }

    /// Feeds one transport event to the engine, timed.
    pub fn input(&mut self, input: Inbound) {
        let kind = match &input {
            Inbound::Opened(_) => "open",
            Inbound::Closed(_) => "close",
            Inbound::PostQuantum(..) => "pq",
            Inbound::Text(tref, text) => {
                self.meter.inbound_msgs += 1;
                self.meter.inbound_bytes += text.len() as u64;
                let kind = kind_of(text);
                label(&mut self.frag_kind, tref, text, kind)
            }
            Inbound::FileOffered { .. }
            | Inbound::FileReceived { .. }
            | Inbound::FileFailed { .. }
            | Inbound::FileSent { .. }
            | Inbound::RelayGone(_) => "file",
            Inbound::ReviewVerdict { .. } => "review",
        };
        let sw = Stopwatch::start();
        let effects = self.engine.handle(input);
        let ns = sw.ns();
        let (msgs, bytes) = size(&effects);
        self.meter
            .handle
            .entry(kind)
            .or_default()
            .add(ns, msgs, bytes);
        self.meter.count(ns, msgs, bytes);
        self.transport.apply(effects);
    }

    /// Runs the engine's timers, timed.
    pub fn tick(&mut self) {
        let sw = Stopwatch::start();
        let effects = self.engine.tick();
        let ns = sw.ns();
        let (msgs, bytes) = size(&effects);
        self.meter.tick.add(ns, msgs, bytes);
        self.meter.count(ns, msgs, bytes);
        self.transport.apply(effects);
    }
}

/// Transport messages and bytes in `effects`.
fn size(effects: &Effects) -> (u64, u64) {
    let bytes = effects.send.iter().map(|o| o.text.len() as u64).sum();
    (effects.send.len() as u64, bytes)
}

/// Every member's budgets at their plain size, raids and near-duplicates off: the simulation
/// admits a thousand members in seconds (a raid, to the host) and posts one templated text
/// ("busy 00042: …", one shape) from a few of them many times a minute. The
/// benchmark measures the engine's speed under the default budgets, not the abuse policy
/// (the engine's `ratelimit_*` tests cover that).
fn bench_standing(engine: &mut Engine) {
    let cfg = engine.abuse_config();
    engine.set_abuse_config(zaun_community_engine::AbuseConfig {
        new_pct: 100,
        raid_new_pct: 100,
        trusted_pct: 100,
        owner_pct: 100,
        raid_joins: 0,
        near_duplicates: 0,
        ..cfg
    });
}
