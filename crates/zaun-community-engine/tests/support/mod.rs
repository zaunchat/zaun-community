//! A small test client for the engine over [`MemoryTransport`] with a [`ManualClock`]:
//! keys, a genesis descriptor and delegation for the host key, envelopes in and out
//! (fragmented both ways), and parsed responses and events. Independent of the protocol
//! crate's own client.
#![allow(dead_code, clippy::unwrap_used, clippy::expect_used)]

mod bots;
mod client;
mod genesis;
mod session;

#[allow(unused_imports)]
pub use bots::mark_external_bot;
#[allow(unused_imports)]
pub use client::{Client, code, ok};
#[allow(unused_imports)]
pub use genesis::{Genesis, genesis, genesis_with_root, registration};
#[allow(unused_imports)]
pub use session::secret_of;

use std::path::PathBuf;
use std::sync::Arc;

use tempfile::TempDir;
use zaun_community_engine::clock::ManualClock;
use zaun_community_engine::transport::{Inbound, MemoryTransport};
use zaun_community_engine::{CreationPolicy, Engine, EngineConfig, HostKeys, HostSecret};
use zaun_community_protocol::crypto::{SECRET_KEY_LEN, SecretKey};

/// 2026-11-24T00:00:00Z.
pub const T0: u64 = 1_795_478_400_000;

/// The engine, its clock and database, and the transport log.
pub struct Net {
    pub engine: Engine,
    pub clock: Arc<ManualClock>,
    pub transport: MemoryTransport,
    pub dir: TempDir,
    pub path: PathBuf,
    host_key: [u8; SECRET_KEY_LEN],
    /// The host secret (`secret.key`).
    pub secret: HostSecret,
    pub config: EngineConfig,
}

impl Net {
    /// A fresh host with open community creation.
    pub fn new() -> Self {
        Self::with_config(EngineConfig {
            creation: CreationPolicy::Open,
            ..EngineConfig::default()
        })
    }

    /// A fresh host with `config`.
    pub fn with_config(config: EngineConfig) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("host.db");
        let host_key = *SecretKey::generate().unwrap().expose_secret();
        let secret = HostSecret::generate().unwrap();
        let clock = Arc::new(ManualClock::new(T0));
        let keys = HostKeys {
            host: SecretKey::from_bytes(&host_key),
            secret: secret.clone(),
        };
        let engine = Engine::open(&path, keys, config.clone(), clock.clone()).unwrap();
        Self {
            engine,
            clock,
            transport: MemoryTransport::default(),
            dir,
            path,
            host_key,
            secret,
            config,
        }
    }

    /// Drops the engine and opens a new one on the same database, key and clock.
    pub fn restart(&mut self) {
        let fresh = Engine::open(
            &self.path,
            self.keys(),
            self.config.clone(),
            self.clock.clone(),
        )
        .unwrap();
        self.engine = fresh;
    }

    /// Feeds one transport event and records the effects.
    pub fn feed(&mut self, input: Inbound) {
        let effects = self.engine.handle(input);
        self.transport.apply(effects);
    }

    /// Runs the engine's timers.
    pub fn tick(&mut self) {
        let effects = self.engine.tick();
        self.transport.apply(effects);
    }

    /// Moves the clock and ticks.
    pub fn advance(&mut self, ms: u64) {
        self.clock.advance(ms);
        self.tick();
    }

    /// A new client connection.
    pub fn connect(&mut self, name: &str) -> Client {
        let client = Client::new(name);
        self.feed(Inbound::Opened(client.tref.clone()));
        client
    }

    /// Every member's own budgets at their plain size, whatever its standing (tests of the
    /// categories and layers; `ratelimit_abuse` tests standing).
    pub fn flat_standing(&mut self) {
        let cfg = self.engine.abuse_config();
        self.engine
            .set_abuse_config(zaun_community_engine::AbuseConfig {
                new_pct: 100,
                raid_new_pct: 100,
                trusted_pct: 100,
                owner_pct: 100,
                ..cfg
            });
    }

    /// The host's public key.
    pub fn host_public_key(&self) -> zaun_community_protocol::keys::PublicKey {
        self.engine.host_public_key().clone()
    }

    /// The host's secret key, to forge what only this host could sign.
    pub fn host_key(&self) -> SecretKey {
        SecretKey::from_bytes(&self.host_key)
    }

    /// The host's keys, to open its database again.
    pub fn keys(&self) -> HostKeys {
        HostKeys {
            host: self.host_key(),
            secret: self.secret.clone(),
        }
    }
}

/// A community: its owner, `members` joined by one invitation, and the `general` channel.
pub struct Fixture {
    pub owner: Client,
    pub members: Vec<Client>,
    pub general: zaun_community_protocol::ids::ChannelId,
    pub genesis: Genesis,
}

/// Creates a community named `name` and admits `n` members through one invitation.
pub fn community(net: &mut Net, name: &str, n: usize) -> Fixture {
    let mut owner = net.connect(&format!("{name}-owner"));
    let (genesis, created) = owner.create(net, name);
    let general =
        serde_json::from_value(created["cursors"]["channels"][0]["channel_id"].clone()).unwrap();
    let link = invite(net, &mut owner);
    let mut members = Vec::new();
    for i in 0..n {
        let mut m = net.connect(&format!("{name}-m{i}"));
        let resp = m.redeem(net, genesis.community_id, &link, &format!("member {i}"));
        ok(&resp);
        members.push(m);
    }
    Fixture {
        owner,
        members,
        general,
        genesis,
    }
}

/// Creates an unlimited, non-expiring invitation; returns its secret.
pub fn invite(net: &mut Net, by: &mut Client) -> String {
    let body = ok(&by.call(
        net,
        "invite.create",
        None,
        serde_json::json!({ "max_uses": 0, "expires_in_s": null }),
    ));
    secret_of(body["link"].as_str().unwrap())
}
