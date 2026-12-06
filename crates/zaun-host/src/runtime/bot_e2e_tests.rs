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
use zaun_community_engine::{
    AttachmentLimits, CreationPolicy, Engine, EngineConfig, OperatorBotOp,
};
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

fn guest(name: &str) -> Vec<u8> {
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
            .arg(dir.join(format!("tests/guests/{name}/Cargo.toml")))
            .arg("--target-dir")
            .arg(&target)
            .status()
            .unwrap();
    assert!(status.success(), "guest build failed");
    let file = format!("wasm32-wasip2/release/zaun_bot_test_{name}.wasm");
    std::fs::read(target.join(file)).unwrap()
}

/// An unsigned package of `component` (built for zaun:bot `world`), version `version`.
fn package_of(component: &[u8], world: &str, version: &str, capabilities: &Value) -> Vec<u8> {
    // VIEW_CHANNEL | SEND_MESSAGES
    let manifest = serde_json::to_vec(&json!({"app_id": "org.zaun.echo", "version": version,
        "name": "Echo", "permissions": "65537", "capabilities": capabilities}))
    .unwrap();
    let header = BotPackage {
        app_id: "org.zaun.echo".into(),
        version: version.into(),
        publisher_key: Some(SecretKey::generate().unwrap().public_key()),
        world: format!("zaun:bot/bot@{world}"),
        manifest_sha3: content_hash(&manifest),
        component_sha3: content_hash(component),
        created_at: 1,
    };
    write_unsigned_package(&header, &manifest, component).unwrap()
}

fn package(component: &[u8]) -> Vec<u8> {
    package_of(component, "0.1.0", "1.0.0", &json!({}))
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

fn enabled() -> bool {
    if std::env::var("ZAUN_BOT_GUEST_TESTS").ok().as_deref() == Some("1") {
        return true;
    }
    eprintln!("set ZAUN_BOT_GUEST_TESTS=1 to run");
    false
}

/// A host with the bot bridge, and its owner in a new community.
struct Host {
    pipeline: Pipeline,
    bots: Option<Bots>,
    admin: Sender<AdminJob>,
    owner: Owner,
    community: CommunityId,
    general: String,
    _dir: tempfile::TempDir,
}

impl Host {
    fn start(attachments: bool) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let host_key = SecretKey::generate().unwrap();
        let host_pk = host_key.public_key();
        let clock: Arc<dyn Clock> = Arc::new(SystemClock);
        let log = Logger::new(Level::Off);
        let config = EngineConfig {
            creation: CreationPolicy::Open,
            bots: Some(BotPolicy {
                allow_unsigned: true,
                // The slow guest computes for 2.8 s, past the auto-defer.
                limits: zaun_community_protocol::command::object::ManifestLimits {
                    memory_bytes: Some(64 << 20),
                    cpu_ms: Some(4_000),
                },
                ..BotPolicy::default()
            }),
            attachments: attachments.then(AttachmentLimits::default),
            ..EngineConfig::default()
        };
        let db = dir.path().join("host.db");
        let engine_clock = Arc::clone(&clock);
        let mut pipeline = Pipeline::start_engine(
            move || {
                let keys = zaun_community_engine::HostKeys {
                    host: host_key,
                    secret: zaun_community_engine::HostSecret::generate().unwrap(),
                };
                Ok(Engine::open(&db, keys, config, engine_clock)?)
            },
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
            &SecretKey::generate().unwrap().public_key(),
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
        Self {
            pipeline,
            bots: Some(bots),
            admin,
            owner,
            community: g.community_id(),
            general,
            _dir: dir,
        }
    }

    /// Runs an operator command; its answer.
    fn operator(&self, op: OperatorBotOp) -> Value {
        let (reply, answer) = bounded(1);
        self.admin
            .send(AdminJob::Operator {
                community: self.community,
                op,
                reply,
            })
            .unwrap();
        answer.recv_timeout(WAIT).unwrap().unwrap()
    }

    /// The id of the bot command `name`, once registered.
    fn command_id(&mut self, name: &str) -> Value {
        let updated = self.owner.event(|e| {
            e["type"] == "command.updated"
                && e["body"]["commands"]
                    .as_array()
                    .is_some_and(|c| c.iter().any(|c| c["name"] == name))
        });
        let list = updated["body"]["commands"].as_array().unwrap();
        list.iter().find(|c| c["name"] == name).unwrap()["command_id"].clone()
    }

    /// Runs the bot command `command_id`; the bot's reply message.
    fn run(&mut self, command_id: &Value) -> Value {
        let general = self.general.clone();
        let created = self.owner.call(
            "interaction.create",
            Some(&general),
            json!({"type": 2, "data": {"command_id": command_id, "options": []}}),
        );
        let interaction = created["interaction_id"].clone();
        self.owner.event(|e| {
            e["type"] == "message.created"
                && e["body"]["interaction_metadata"]["interaction_id"] == interaction
        })
    }

    /// Waits for the bot's log line `line`; how many there are.
    fn log_lines(&self, bot: &str, line: &str, at_least: usize) -> usize {
        let logs = self.bots.as_ref().unwrap().logs();
        for _ in 0..POLLS {
            let (lines, _) = logs.after(bot, None);
            let n = lines.iter().filter(|l| l.ends_with(line)).count();
            if n >= at_least {
                return n;
            }
            std::thread::sleep(STEP);
        }
        panic!(
            "{line} not logged {at_least} times: {:?}",
            logs.after(bot, None).0
        );
    }

    fn stop(mut self) {
        drop(self.bots.take());
        drop(self.owner);
        self.pipeline.join_reader();
        self.pipeline.stop_engine();
    }
}

#[test]
fn a_hosted_bot_answers_a_slash_command() {
    if !enabled() {
        return;
    }
    let component = guest("echo");
    let mut h = Host::start(false);

    // The operator installs the bot.
    let card = h.operator(OperatorBotOp::Install {
        package: package(&component),
        grants: None,
        role_position: None,
    });
    let bot_id = card["bot_id"].as_str().unwrap().to_owned();
    let bot_member = card["member_id"].clone();

    // Every member sees the bot and its card.
    h.owner
        .event(|e| e["type"] == "bot.updated" && e["body"]["bot_id"] == bot_id.as_str());
    let listed = h.owner.call("bot.list", None, json!({}));
    assert_eq!(listed["bots"][0]["app_id"], "org.zaun.echo");
    assert_eq!(listed["bots"][0]["state"], "enabled");
    let members = h.owner.call("member.list", None, json!({"limit": 50}));
    let bot = members["members"]
        .as_array()
        .unwrap()
        .iter()
        .find(|m| m["member_id"] == bot_member)
        .unwrap();
    assert_eq!(bot["bot_id"], bot_id.as_str());

    // The bot's init registered `/ping` through its own session.
    let command_id = h.command_id("ping");
    let list = h.owner.call("command.list", None, json!({}));
    assert_eq!(list["commands"][0]["name"], "ping");

    // `/ping` → the bot answers `pong` in the channel, as a reply to the interaction.
    let reply = h.run(&command_id);
    assert_eq!(reply["body"]["content"], "pong");
    assert_eq!(reply["body"]["author_id"], bot_member);
    assert_eq!(reply["channel_id"], h.general.as_str());
    h.stop();
}

/// A real guest whose handler runs past the auto-defer (audit A2): the deferral is ephemeral,
/// a private answer stays with the invoker, and a public one is posted as a follow-up.
#[test]
fn a_slow_bot_keeps_its_private_answer_private() {
    if !enabled() {
        return;
    }
    let component = guest("echo");
    let mut h = Host::start(false);
    h.operator(OperatorBotOp::Install {
        package: package(&component),
        grants: None,
        role_position: None,
    });
    let secret = h.command_id("secret");
    let slow = h.command_id("slow");
    let general = h.general.clone();
    let invoke = |h: &mut Host, id: &Value| {
        h.owner.call(
            "interaction.create",
            Some(&general),
            json!({"type": 2, "data": {"command_id": id, "options": []}}),
        )["interaction_id"]
            .clone()
    };
    let private = |e: &Value, id: &Value, op: &str| {
        e["type"] == "interaction.message"
            && e["body"]["interaction_id"] == *id
            && e["body"]["op"] == op
    };

    let id = invoke(&mut h, &secret);
    let loading = h.owner.event(|e| private(e, &id, "created"));
    assert_eq!(loading["body"]["message"]["flags"], 64 | 128, "{loading}");
    let answer = h.owner.event(|e| private(e, &id, "updated"));
    assert_eq!(answer["body"]["message"]["content"], "hush");

    let id = invoke(&mut h, &slow);
    h.owner.event(|e| private(e, &id, "created"));
    let posted = h.owner.event(|e| {
        e["type"] == "message.created" && e["body"]["interaction_metadata"]["interaction_id"] == id
    });
    assert_eq!(posted["body"]["content"], "late");
    assert!(posted["body"].get("flags").is_none(), "{posted}");
    h.owner.event(|e| private(e, &id, "deleted"));
    // The private answer never reached the channel.
    assert!(!h.owner.received.iter().any(|e| {
        e["type"]
            .as_str()
            .is_some_and(|t| t.starts_with("message."))
            && e["body"]["content"] == "hush"
    }));
    h.stop();
}

/// `bot.remove` with `delete_data` deletes the bot's storage folder once it has stopped.
#[test]
fn removing_a_bot_deletes_its_storage() {
    if !enabled() {
        return;
    }
    let component = guest("echo");
    let mut h = Host::start(false);
    let caps = json!({"storage_bytes": 1024});
    let card = h.operator(OperatorBotOp::Install {
        package: package_of(&component, "0.1.0", "1.0.0", &caps),
        grants: None,
        role_position: None,
    });
    let bot_id = card["bot_id"].as_str().unwrap().to_owned();
    h.command_id("ping");
    let folder = h._dir.path().join("bots").join(&bot_id);
    assert!(folder.exists());
    let bot = zaun_community_protocol::ids::BotId::from_b64(&bot_id).unwrap();
    h.operator(OperatorBotOp::Remove {
        bot,
        delete_data: true,
    });
    for _ in 0..POLLS {
        if !folder.exists() {
            break;
        }
        std::thread::sleep(STEP);
    }
    assert!(!folder.exists());
    h.stop();
}

#[test]
fn a_bot_posts_what_it_uploads_and_hears_ready_after_an_update() {
    if !enabled() {
        return;
    }
    let component = guest("echo2");
    let mut h = Host::start(true);
    let caps = json!({"attachments": true});
    let card = h.operator(OperatorBotOp::Install {
        package: package_of(&component, "0.2.0", "1.0.0", &caps),
        grants: None,
        role_position: None,
    });
    let bot_id = card["bot_id"].as_str().unwrap().to_owned();
    let member = card["member_id"].as_str().unwrap().to_owned();
    h.log_lines(&bot_id, &format!("ready {member}"), 1);

    // The id `messages.upload` answers names the file in the bot's next message.
    let upload = h.command_id("upload");
    let posted = h.run(&upload);
    assert_eq!(posted["body"]["content"], "file", "{posted}");
    let files = posted["body"]["attachments"].as_array().unwrap();
    assert_eq!(files.len(), 1, "{posted}");
    assert_eq!(files[0]["name"], "a.txt");
    // A malformed attachment id is refused with what is wrong.
    let quoted = h.command_id("quoted");
    let refused = h.run(&quoted);
    let text = refused["body"]["content"].as_str().unwrap_or_default();
    assert!(text.starts_with("BAD_REQUEST bad request"), "{text}");

    // An update starts a new instance on the same connection: it hears `ready` too.
    let bot = zaun_community_protocol::ids::BotId::from_b64(&bot_id).unwrap();
    h.operator(OperatorBotOp::Update {
        bot,
        package: package_of(&component, "0.2.0", "1.0.1", &caps),
    });
    h.log_lines(&bot_id, &format!("ready {member}"), 2);
    let ping = h.command_id("ping");
    let pong = h.run(&ping);
    assert!(
        pong["body"]["content"]
            .as_str()
            .is_some_and(|t| t.starts_with("pong")),
        "{pong}"
    );
    h.stop();
}

/// A large bot (a JavaScript one is ~24 MB) compiles for seconds when it starts: meanwhile
/// another bot still answers. `ZAUN_BOT_LARGE_ZBOT` names the `.zbot` to start.
#[test]
#[allow(clippy::disallowed_methods, reason = "a test measures real time")]
fn starting_a_large_bot_does_not_stall_another() {
    let Some(path) = std::env::var_os("ZAUN_BOT_LARGE_ZBOT") else {
        eprintln!("set ZAUN_BOT_LARGE_ZBOT to a large .zbot to run");
        return;
    };
    if !enabled() {
        return;
    }
    let mut h = Host::start(false);
    h.operator(OperatorBotOp::Install {
        package: package(&guest("echo")),
        grants: None,
        role_position: None,
    });
    let ping = h.command_id("ping");
    let card = h.operator(OperatorBotOp::Install {
        package: std::fs::read(path).unwrap(),
        grants: None,
        role_position: None,
    });
    let big =
        zaun_community_protocol::ids::BotId::from_b64(card["bot_id"].as_str().unwrap()).unwrap();
    for _ in 0..2 {
        // Started again, it compiles again (no code cache here); the echo bot answers in time.
        h.operator(OperatorBotOp::Disable(big));
        h.operator(OperatorBotOp::Enable(big));
        let at = std::time::Instant::now();
        let pong = h.run(&ping);
        assert_eq!(pong["body"]["content"], "pong");
        assert!(at.elapsed() < Duration::from_secs(3), "{:?}", at.elapsed());
    }
    h.stop();
}
