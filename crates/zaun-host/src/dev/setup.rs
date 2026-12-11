//! Starting a dev session: a fresh engine and bot runtime over the in-process port, a
//! community with `#general`, `#moderation` and a voice channel, and its two members.

use std::collections::{BTreeMap, HashMap};
use std::io::Write;
use std::sync::{Arc, Mutex};

use crossbeam_channel::unbounded;
use serde_json::{Value, json};
use zaun_community_engine::bot_policy::BotPolicy;
use zaun_community_engine::clock::{Clock, SystemClock};
use zaun_community_engine::{
    AttachmentLimits, CreationPolicy, Engine, EngineConfig, HostKeys, VoiceConfig,
};
use zaun_community_protocol::client::member::{InvitePayload, redeem_body};
use zaun_community_protocol::client::owner::{DescriptorContent, HostInfo, create_body, genesis};
use zaun_community_protocol::command::invite;
use zaun_community_protocol::crypto::SecretKey;
use zaun_community_protocol::ids::Nonce;
use zaun_community_protocol::model::ChannelKind;

use super::DevOptions;
use super::data::DataDir;
use super::member::DevMember;
use super::package::DevBot;
use super::port::DevPort;
use super::session::Session;
use crate::bots::{Bots, BotsSetup};
use crate::log::Level;
use crate::prelude::*;
use crate::runtime::{AdminJob, Pipeline};

/// Who the session's members are: "you" (the owner) and "tester".
pub const MEMBERS: [&str; 2] = ["you", "tester"];
/// The community's name.
const COMMUNITY: &str = "Dev (throwaway)";
/// The placeholder address in the descriptor: dev never dials anything.
const NO_ADDRESS: &str = "simplex:/contact#/?v=2&smp=dev.invalid";

fn dev_err(what: &str) -> impl Fn(Value) -> HostError + '_ {
    move |e| HostError::Dev(format!("{what}: {e}"))
}

/// Starts the engine and the runtime, then sets the community up (no bot yet).
///
/// # Errors
/// [`HostError`] when the engine, the runtime or a setup request fails.
pub fn start<'a>(
    opts: &DevOptions,
    bot: &DevBot,
    out: &'a mut dyn Write,
) -> Result<Session<'a>, HostError> {
    let dir = DataDir::open(opts.data.as_deref())?;
    let clock: Arc<dyn Clock> = Arc::new(SystemClock);
    let keys = HostKeys::generate().map_err(|e| HostError::Dev(e.to_string()))?;
    let host_pk = keys.host.public_key();
    let log = Logger::new(Level::Warn);
    let db = dir.path().join("host.db");
    let engine_clock = Arc::clone(&clock);
    let config = engine_config(bot);
    let mut pipeline = Pipeline::start_engine(
        move || Ok(Engine::open(&db, keys, config, engine_clock)?),
        Arc::clone(&clock),
        log,
    )?;
    let admin = pipeline.admin().ok_or(HostError::EngineStopped)?;
    let link = pipeline.local_link().ok_or(HostError::EngineStopped)?;
    let files = Arc::new(Files::new(dir.path()));
    let crash_tx = admin.clone();
    let setup = BotsSetup {
        link,
        runtime: zaun_bot_runtime::RuntimeConfig {
            cache_dir: None,
            storage_dir: dir.path().join("bots"),
            http: zaun_bot_runtime::HttpConfig::default(),
        },
        host_key: host_pk.clone(),
        files: Arc::clone(&files),
        clock: Arc::clone(&clock),
        voice_direct: false,
        review_timeout_ms: zaun_community_protocol::limits::REVIEW_TIMEOUT_DEFAULT_MS,
        crashed: Box::new(move |bot| drop(crash_tx.send(AdminJob::Crashed(bot)))),
        log_entries: crate::bots::log_sender(admin.clone()),
        budgets: crate::bots::convert::BotBudgets::default(),
    };
    let bots = Bots::start(setup, log)?;
    drop(admin.send(AdminJob::LoadHosted));

    let (frames_tx, frames) = unbounded();
    let (events_tx, events_rx) = unbounded();
    let friends: Vec<i64> = (1..=2).collect();
    let port = Arc::new(DevPort {
        out: frames_tx,
        events: Mutex::new(Some(events_tx.clone())),
        friends: friends.clone(),
    });
    pipeline.attach(Arc::clone(&port), events_rx.into_iter(), files, 8, log)?;
    let mut members = Vec::new();
    for (name, friend) in MEMBERS.iter().zip(friends) {
        members.push(DevMember::new(name, friend, events_tx.clone())?);
    }
    drop(events_tx);

    let mut s = Session {
        pipeline: Some(pipeline),
        logs: Some(bots.logs()),
        bots: Some(bots),
        log_cursor: None,
        admin,
        frames,
        port,
        members,
        community: None,
        channels: BTreeMap::new(),
        names: HashMap::new(),
        message_channels: HashMap::new(),
        interaction_channels: HashMap::new(),
        installed: None,
        registrations: 0,
        load_mark: 0,
        loads: 0,
        clock,
        out,
        dir,
    };
    s.create(&host_pk)?;
    s.add_tester()?;
    Ok(s)
}

/// The engine of a dev host: open creation, bots allowed unsigned with every capability and
/// any network host, voice signalling without ICE servers.
fn engine_config(bot: &DevBot) -> EngineConfig {
    let mut bots = BotPolicy {
        allow_unsigned: true,
        any_network: true,
        ..BotPolicy::default()
    };
    // A bot asking for a service next to the host gets it here.
    let local = bot
        .manifest
        .get("capabilities")
        .and_then(|c| c.get("local_network"));
    if let Some(list) = local.and_then(Value::as_array) {
        let local = list.iter().filter_map(Value::as_str).map(str::to_owned);
        bots.ceiling.capabilities.local_network = local.collect();
    }
    EngineConfig {
        creation: CreationPolicy::Open,
        bots: Some(bots),
        attachments: Some(AttachmentLimits::default()),
        voice: Some(VoiceConfig::default()),
        ..EngineConfig::default()
    }
}

impl Session<'_> {
    /// `session.hello` as member `who`; the welcome.
    fn hello(&mut self, who: usize) -> Result<Value, HostError> {
        let body = json!({"versions": {"min": 1, "max": 1},
            "client_nonce": Nonce::random().map_err(|e| HostError::Dev(e.to_string()))?,
            "capabilities": ["frag"], "community_id": self.community});
        self.call(who, "session.hello", None, &body)
            .map_err(dev_err("session.hello"))
    }

    /// "you" creates the community and its channels.
    fn create(
        &mut self,
        host_pk: &zaun_community_protocol::keys::PublicKey,
    ) -> Result<(), HostError> {
        let welcome = self.hello(0)?;
        let challenge = serde_json::from_value(welcome["host_challenge"].clone())
            .map_err(|e| HostError::Dev(e.to_string()))?;
        let now = self.clock.now_ms();
        let host = HostInfo::new(host_pk.clone(), vec![NO_ADDRESS.to_owned()]);
        let key = |_| SecretKey::generate().map_err(|e| HostError::Dev(e.to_string()));
        let g = genesis(
            &key(())?,
            &key(())?.public_key(),
            &self.members[0].key.public_key(),
            DescriptorContent::new(COMMUNITY),
            &host,
            now,
        )
        .map_err(|e| HostError::Dev(e.to_string()))?;
        let body = create_body(&g, &self.members[0].key, challenge, MEMBERS[0], now)
            .map_err(|e| HostError::Dev(e.to_string()))?;
        self.community = Some(g.community_id());
        let body = serde_json::to_value(&body).map_err(|e| HostError::Dev(e.to_string()))?;
        let created = self
            .call(0, "community.create", None, &body)
            .map_err(dev_err("community.create"))?;
        let general = created["cursors"]["channels"][0]["channel_id"].clone();
        self.channels.insert(
            "general".into(),
            general.as_str().unwrap_or_default().into(),
        );
        self.joined(0, &created["member_id"]);
        for (name, kind) in [
            ("moderation", ChannelKind::Text),
            ("voice", ChannelKind::Voice),
        ] {
            let kind = serde_json::to_value(kind).map_err(|e| HostError::Dev(e.to_string()))?;
            let body = json!({"kind": kind, "name": name});
            let ch = self
                .call(0, "channel.create", None, &body)
                .map_err(dev_err("channel.create"))?;
            let id = ch["channel_id"].as_str().unwrap_or_default().to_owned();
            self.channels.insert(name.into(), id);
        }
        Ok(())
    }

    /// "you" invites "tester", who joins.
    fn add_tester(&mut self) -> Result<(), HostError> {
        let body = invite::Create {
            channel_id: None,
            max_uses: 1,
            expires_in_s: None,
            default_role_ids: None,
            requires_approval: None,
            pre_approved: None,
            sponsored: None,
            admission_overrides: None,
        };
        let body = serde_json::to_value(&body).map_err(|e| HostError::Dev(e.to_string()))?;
        let link = self
            .call(0, "invite.create", None, &body)
            .map_err(dev_err("invite.create"))?;
        let link = link["link"].as_str().unwrap_or_default();
        let invite = InvitePayload::parse(link).map_err(|e| HostError::Dev(e.to_string()))?;
        let welcome = self.hello(1)?;
        let challenge = serde_json::from_value(welcome["host_challenge"].clone())
            .map_err(|e| HostError::Dev(e.to_string()))?;
        let now = self.clock.now_ms();
        let body = redeem_body(&invite, &self.members[1].key, challenge, MEMBERS[1], now)
            .map_err(|e| HostError::Dev(e.to_string()))?;
        let body = serde_json::to_value(&body).map_err(|e| HostError::Dev(e.to_string()))?;
        let admitted = self
            .call(1, "invite.redeem", None, &body)
            .map_err(dev_err("invite.redeem"))?;
        self.joined(1, &admitted["member_id"]);
        Ok(())
    }

    fn joined(&mut self, who: usize, id: &Value) {
        let id = id.as_str().unwrap_or_default().to_owned();
        self.names.insert(id.clone(), MEMBERS[who].to_owned());
        self.members[who].member_id = Some(id);
    }
}
