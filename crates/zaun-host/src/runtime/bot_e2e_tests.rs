//! End to end: a real engine in the pipeline, the hosted-bot bridge and a real WebAssembly
//! guest (`zaun-bot-runtime/tests/guests/echo`). The owner talks to the host over the fake
//! SimpleX port, installs the bot as the operator, and runs its slash command. Building the
//! guest needs `wasm32-wasip2`, so this runs only with `ZAUN_BOT_GUEST_TESTS=1`.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use crossbeam_channel::{Receiver, Sender, bounded, unbounded};
use serde_json::{Value, json};
use zaun_community_engine::bot_policy::BotPolicy;
use zaun_community_engine::clock::{Clock, SystemClock};
use zaun_community_engine::{CreationPolicy, Engine, EngineConfig, OperatorBotOp};
use zaun_community_protocol::client::owner::{DescriptorContent, HostInfo, create_body, genesis};
use zaun_community_protocol::crypto::{SecretKey, content_hash};
use zaun_community_protocol::framing::{
    FragId, Inbound as Frame, Pushed, Reassembler, classify, encode,
};
use zaun_community_protocol::ids::{CommunityId, Nonce, RequestId};
use zaun_community_protocol::signed::{BotPackage, write_unsigned_package};

use super::fakes::{Call, FakePort};
use super::{AdminJob, Pipeline};
use crate::bots::{Bots, BotsSetup};
use crate::files::Files;
use crate::log::{Level, Logger};
use crate::transport::TransportEvent;

const WAIT: Duration = Duration::from_secs(20);
/// Polls of [`STEP`] before giving up (about [`WAIT`]).
const POLLS: u32 = 200;
const STEP: Duration = Duration::from_millis(100);
const FRIEND: i64 = 5;

fn guest() -> Vec<u8> {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../zaun-bot-runtime");
    let target = dir.join("../../target/guests");
    let status =
        std::process::Command::new(std::env::var("CARGO").unwrap_or_else(|_| "cargo".into()))
            .args([
                "build",
                "--release",
                "--target",
                "wasm32-wasip2",
                "--manifest-path",
            ])
            .arg(dir.join("tests/guests/echo/Cargo.toml"))
            .arg("--target-dir")
            .arg(&target)
            .status()
            .unwrap();
    assert!(status.success(), "guest build failed");
    std::fs::read(target.join("wasm32-wasip2/release/zaun_bot_test_echo.wasm")).unwrap()
}

fn package(component: &[u8]) -> Vec<u8> {
    // VIEW_CHANNEL | SEND_MESSAGES
    let manifest = serde_json::to_vec(&json!({"app_id": "org.zaun.echo", "version": "1.0.0",
        "name": "Echo", "permissions": "65537", "capabilities": {}}))
    .unwrap();
    let header = BotPackage {
        app_id: "org.zaun.echo".into(),
        version: "1.0.0".into(),
        publisher_key: Some(SecretKey::generate().unwrap().public_key()),
        world: "zaun:bot/bot@0.1.0".into(),
        manifest_sha3: content_hash(&manifest),
        component_sha3: content_hash(component),
        created_at: 1,
    };
    write_unsigned_package(&header, &manifest, component).unwrap()
}

/// The owner, over the fake SimpleX port.
struct Owner {
    events: Sender<TransportEvent>,
    calls: Receiver<Call>,
    reasm: Reassembler,
    responses: Vec<Value>,
    received: Vec<Value>,
    community: Option<CommunityId>,
}

impl Owner {
    fn send(&mut self, kind: &str, channel: Option<&str>, body: &Value) -> RequestId {
        let rid = RequestId::random().unwrap();
        let mut env = json!({"v": 1, "type": kind, "request_id": rid,
            "community_id": self.community, "body": body});
        if let Some(ch) = channel {
            env["channel_id"] = json!(ch);
        }
        let messages = encode(&env.to_string(), 13_124, FragId::random().unwrap())
            .unwrap()
            .into_messages();
        for text in messages {
            self.events
                .send(TransportEvent::Frame(FRIEND, text))
                .unwrap();
        }
        rid
    }

    /// Reads what the host sent, waiting at most `wait` for the next message.
    fn pump(&mut self, wait: Duration) -> bool {
        let Ok(call) = self.calls.recv_timeout(wait) else {
            return false;
        };
        let Call::Send(FRIEND, text) = call else {
            return true;
        };
        let json = match classify(&text) {
            Frame::Whole(j) => j.to_owned(),
            Frame::Fragment(f) => match self.reasm.push(f, 0) {
                Pushed::Complete(j) => j,
                _ => return true,
            },
            _ => return true,
        };
        let v: Value = serde_json::from_str(&json).unwrap();
        match v["type"].as_str() {
            Some("response") => self.responses.push(v),
            Some("events") => self
                .received
                .extend(v["body"]["events"].as_array().unwrap().iter().cloned()),
            _ => self.received.push(v),
        }
        true
    }

    fn call(&mut self, kind: &str, channel: Option<&str>, body: Value) -> Value {
        let rid = json!(self.send(kind, channel, &body));
        for _ in 0..POLLS {
            if let Some(i) = self.responses.iter().position(|r| r["request_id"] == rid) {
                let resp = self.responses.remove(i);
                assert_eq!(resp["ok"], true, "{kind}: {resp}");
                return resp["body"].clone();
            }
            self.pump(STEP);
        }
        panic!("no response to {kind}");
    }

    fn event(&mut self, pred: impl Fn(&Value) -> bool) -> Value {
        for _ in 0..POLLS {
            if let Some(e) = self.received.iter().find(|e| pred(e)) {
                return e.clone();
            }
            self.pump(STEP);
        }
        panic!(
            "event not received; got {:?}",
            self.received.iter().map(|e| &e["type"]).collect::<Vec<_>>()
        );
    }
}

#[test]
fn a_hosted_bot_answers_a_slash_command() {
    if std::env::var("ZAUN_BOT_GUEST_TESTS").ok().as_deref() != Some("1") {
        eprintln!("set ZAUN_BOT_GUEST_TESTS=1 to run");
        return;
    }
    let component = guest();
    let dir = tempfile::tempdir().unwrap();
    let host_key = SecretKey::generate().unwrap();
    let host_pk = host_key.public_key();
    let clock: Arc<dyn Clock> = Arc::new(SystemClock);
    let log = Logger::new(Level::Off);
    let config = EngineConfig {
        creation: CreationPolicy::Open,
        bots: Some(BotPolicy {
            allow_unsigned: true,
            ..BotPolicy::default()
        }),
        ..EngineConfig::default()
    };
    let db = dir.path().join("host.db");
    let engine_clock = Arc::clone(&clock);
    let mut pipeline = Pipeline::start_engine(
        move || Ok(Engine::open(&db, host_key, config, engine_clock)?),
        Arc::clone(&clock),
        log,
    )
    .unwrap();
    let setup = BotsSetup {
        link: pipeline.local_link().unwrap(),
        runtime: zaun_bot_runtime::RuntimeConfig {
            cache_dir: None,
            storage_dir: dir.path().join("bots"),
            http: zaun_bot_runtime::HttpConfig::default(),
        },
        host_key: host_pk.clone(),
        files: Arc::new(Files::new(dir.path())),
        clock: Arc::clone(&clock),
        voice_direct: false,
        crashed: Box::new(|_| {}),
    };
    let bots = Bots::start(setup, log).unwrap();
    let admin = pipeline.admin().unwrap();
    admin.send(AdminJob::LoadHosted).unwrap();

    let (calls_tx, calls) = unbounded();
    let port = Arc::new(FakePort {
        calls: calls_tx,
        connections: 0,
        friends: Vec::new(),
        refuse_files: None,
    });
    let (events_tx, events_rx) = bounded::<TransportEvent>(64);
    let files = Arc::new(Files::new(dir.path()));
    pipeline
        .attach(port, events_rx.into_iter(), files, 10, log)
        .unwrap();
    events_tx
        .send(TransportEvent::Opened(FRIEND, true))
        .unwrap();
    let mut owner = Owner {
        events: events_tx,
        calls,
        reasm: Reassembler::new(),
        responses: Vec::new(),
        received: Vec::new(),
        community: None,
    };

    // The owner creates a community.
    let welcome = owner.call(
        "session.hello",
        None,
        json!({"versions": {"min": 1, "max": 1},
        "client_nonce": Nonce::random().unwrap(), "capabilities": ["frag"], "community_id": null}),
    );
    let challenge = serde_json::from_value(welcome["host_challenge"].clone()).unwrap();
    let owner_key = SecretKey::generate().unwrap();
    let now = clock.now_ms();
    let host = HostInfo::new(host_pk, vec!["simplex:/contact#/?v=2&smp=test".to_owned()]);
    let g = genesis(
        &SecretKey::generate().unwrap(),
        &owner_key.public_key(),
        DescriptorContent::new("Bots"),
        &host,
        now,
    )
    .unwrap();
    let create = create_body(&g, &owner_key, challenge, "Owner", now).unwrap();
    owner.community = Some(g.community_id());
    let created = owner.call(
        "community.create",
        None,
        serde_json::to_value(&create).unwrap(),
    );
    let general = created["cursors"]["channels"][0]["channel_id"]
        .as_str()
        .unwrap()
        .to_owned();

    // The operator installs the bot.
    let (reply, answer) = bounded(1);
    admin
        .send(AdminJob::Operator {
            community: g.community_id(),
            op: OperatorBotOp::Install {
                package: package(&component),
                grants: None,
                role_position: None,
            },
            reply,
        })
        .unwrap();
    let card = answer.recv_timeout(WAIT).unwrap().unwrap();
    let bot_id = card["bot_id"].as_str().unwrap().to_owned();
    let bot_member = card["member_id"].clone();

    // Every member sees the bot and its card.
    owner.event(|e| e["type"] == "bot.updated" && e["body"]["bot_id"] == bot_id.as_str());
    let listed = owner.call("bot.list", None, json!({}));
    assert_eq!(listed["bots"][0]["app_id"], "org.zaun.echo");
    assert_eq!(listed["bots"][0]["state"], "enabled");
    let members = owner.call("member.list", None, json!({"limit": 50}));
    let bot = members["members"]
        .as_array()
        .unwrap()
        .iter()
        .find(|m| m["member_id"] == bot_member)
        .unwrap();
    assert_eq!(bot["bot_id"], bot_id.as_str());

    // The bot's init registered `/ping` through its own session.
    let updated = owner.event(|e| {
        e["type"] == "command.updated"
            && e["body"]["commands"]
                .as_array()
                .is_some_and(|c| !c.is_empty())
    });
    let command_id = updated["body"]["commands"][0]["command_id"].clone();
    let list = owner.call("command.list", None, json!({}));
    assert_eq!(list["commands"][0]["name"], "ping");

    // `/ping` → the bot answers `pong` in the channel, as a reply to the interaction.
    let created = owner.call(
        "interaction.create",
        Some(&general),
        json!({"type": 2, "data": {"command_id": command_id, "options": []}}),
    );
    let interaction = created["interaction_id"].clone();
    let reply = owner.event(|e| {
        e["type"] == "message.created"
            && e["body"]["interaction_metadata"]["interaction_id"] == interaction
    });
    assert_eq!(reply["body"]["content"], "pong");
    assert_eq!(reply["body"]["author_id"], bot_member);
    assert_eq!(reply["channel_id"], general.as_str());

    drop(bots);
    drop(owner);
    pipeline.join_reader();
    pipeline.stop_engine();
}
