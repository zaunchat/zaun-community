//! The compatibility matrix (ADR-0021): the released `example-ping` package of every
//! `zaun:bot` world (`tests/compat/`, see its `SOURCES`) still installs and runs on this
//! host. Unlike the guests in `tests/guests/`, built from source with today's toolchain, these
//! are the bytes past `wit-bindgen` and `zbot` versions produced, as hosts hold them. They need
//! no wasm toolchain, so they run in every `cargo test`.
#![allow(clippy::unwrap_used, clippy::expect_used)]
#![allow(clippy::disallowed_methods, reason = "a test waits on real time")]

use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::{Value, json};
use zaun_bot_runtime::{
    BotInput, Capabilities, Grants, HostLink, Limits, Runtime, RuntimeConfig, RuntimeReport,
};
use zaun_community_protocol::signed::{SUPPORTED_WORLDS, parse_package, verify_package};

/// Every world a released host ran, with the package that stands for it. A world is never
/// removed from this list or from a host.
const CORPUS: [&str; 6] = ["0.1.0", "0.2.0", "0.3.0", "0.4.0", "0.5.0", "0.6.0"];

type Sent = Arc<Mutex<Vec<(String, Value)>>>;

struct Link(Sent);

impl HostLink for Link {
    fn command(&self, kind: &str, _: Option<&str>, body: String) -> Result<String, String> {
        let body: Value = serde_json::from_str(&body).unwrap();
        self.0.lock().unwrap().push((kind.to_owned(), body));
        Ok(match kind {
            "command.set" => json!({"commands": [
                {"command_id": "AAAAAAAAAAAAAAAAAAAAAQ", "type": 1, "name": "ping"}
            ]}),
            _ => json!({}),
        }
        .to_string())
    }

    fn upload(&self, _: &str, _: &str, _: &str, _: Vec<u8>) -> Result<String, String> {
        Err(r#"{"code":"UNSUPPORTED_FEATURE"}"#.to_owned())
    }
}

/// The component of `tests/compat/ping-<world>.zbot`, after checking its header names it.
fn component(world: &str) -> Vec<u8> {
    let path =
        Path::new(env!("CARGO_MANIFEST_DIR")).join(format!("tests/compat/ping-{world}.zbot"));
    let bytes = std::fs::read(&path).unwrap();
    let verified = verify_package(parse_package(&bytes).unwrap(), true).unwrap();
    assert_eq!(verified.header.world, format!("zaun:bot/bot@{world}"));
    verified.component
}

fn wait_for(sent: &Sent, what: &str, pred: impl Fn(&str, &Value) -> bool) -> Value {
    for _ in 0..600 {
        if let Some((_, b)) = sent.lock().unwrap().iter().find(|(k, b)| pred(k, b)) {
            return b.clone();
        }
        std::thread::sleep(Duration::from_millis(25));
    }
    panic!("{what}: not sent: {:?}", sent.lock().unwrap());
}

#[test]
fn the_host_runs_every_world_it_ever_ran() {
    let runtime_worlds: Vec<&str> = zaun_bot_runtime::SUPPORTED_WORLDS.to_vec();
    // The install check and the runtime agree, and neither dropped a world.
    assert_eq!(runtime_worlds, SUPPORTED_WORLDS);
    for world in CORPUS {
        let name = format!("zaun:bot/bot@{world}");
        assert!(SUPPORTED_WORLDS.contains(&name.as_str()), "{name} dropped");
    }
    // A new world gets its released package here once zaun-bot releases it.
    let newest = SUPPORTED_WORLDS.last().unwrap();
    let in_corpus = CORPUS
        .iter()
        .any(|w| format!("zaun:bot/bot@{w}") == *newest);
    if !in_corpus {
        eprintln!("{newest} has no released package in tests/compat yet");
    }
}

#[test]
fn released_bots_of_every_world_load_and_answer() {
    let dir = tempfile::tempdir().unwrap();
    let runtime = Runtime::start(RuntimeConfig {
        cache_dir: None,
        storage_dir: dir.path().to_path_buf(),
        ..RuntimeConfig::default()
    })
    .unwrap();
    let reports = runtime.reports();
    let mut links = Vec::new();
    for (i, world) in CORPUS.iter().enumerate() {
        let sent: Sent = Arc::default();
        let id = format!("ping{i}");
        let grants = Grants {
            permissions: 0,
            capabilities: Capabilities::default(),
        };
        let link = Box::new(Link(Arc::clone(&sent)));
        runtime
            .load(
                &id,
                &component(world),
                grants,
                Limits::default(),
                link,
                Vec::new(),
            )
            .unwrap();
        links.push((world, id, sent));
    }
    for (world, id, sent) in &links {
        let set = wait_for(sent, world, |k, _| k == "command.set");
        assert_eq!(set["commands"][0]["name"], "ping", "{world}");
        let interaction = json!({
            "interaction_id": format!("i-{id}"), "type": 2, "bot_id": id, "channel_id": "c1",
            "member": {"member_id": "u1", "display_name": "u", "role_ids": [], "joined_at": 0},
            "app_permissions": "0",
            "data": {"command_id": "AAAAAAAAAAAAAAAAAAAAAQ", "name": "ping", "type": 1},
            "created_at": 0
        });
        runtime
            .deliver(id, BotInput::Interaction(interaction.to_string()))
            .unwrap();
        let reply = wait_for(sent, world, |k, b| {
            k == "interaction.respond" && b["interaction_id"] == format!("i-{id}")
        });
        assert_eq!(reply["data"]["content"], "pong 🏓", "{world}: {reply}");
    }
    // None was disabled or trapped on the way.
    while let Ok(r) = reports.try_recv() {
        assert!(
            !matches!(
                r,
                RuntimeReport::Disabled { .. } | RuntimeReport::Trapped { .. }
            ),
            "{r:?}"
        );
    }
}
