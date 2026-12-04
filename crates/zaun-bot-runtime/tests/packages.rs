//! Real bot packages load: every `.zbot` in the directories `ZAUN_BOT_PACKAGES` names
//! (colon-separated; the zaun-bot release assets of each contract version), with every
//! capability granted, starts and registers its commands. Skipped when unset.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::time::Duration;

use serde_json::{Value, json};
use zaun_bot_runtime::{
    Capabilities, Grants, HostLink, Limits, Runtime, RuntimeConfig, RuntimeReport,
};
use zaun_community_protocol::signed::{parse_package, verify_package};

struct Link;

impl HostLink for Link {
    fn command(&self, kind: &str, _: Option<&str>, body: String) -> Result<String, String> {
        let body: Value = serde_json::from_str(&body).unwrap();
        Ok(match kind {
            "command.set" => {
                let n = body["commands"].as_array().map_or(0, Vec::len);
                json!({"commands": (0..n).map(|i| json!({"command_id": format!("{i:0>22}"),
                    "type": 1, "name": format!("c{i}")})).collect::<Vec<_>>()})
            }
            _ => json!({}),
        }
        .to_string())
    }
    fn upload(&self, _: &str, _: &str, _: &str, _: Vec<u8>) -> Result<String, String> {
        Err(r#"{"code":"UNSUPPORTED"}"#.to_owned())
    }
}

#[test]
fn release_packages_load() {
    let Ok(dirs) = std::env::var("ZAUN_BOT_PACKAGES") else {
        eprintln!("skipped: set ZAUN_BOT_PACKAGES");
        return;
    };
    let tmp = tempfile::tempdir().unwrap();
    let runtime = Runtime::start(RuntimeConfig {
        cache_dir: Some(tmp.path().join("cache")),
        storage_dir: tmp.path().join("bots"),
        ..RuntimeConfig::default()
    })
    .unwrap();
    let reports = runtime.reports();
    let mut seen = 0;
    for dir in dirs.split(':') {
        for entry in std::fs::read_dir(dir).unwrap().flatten() {
            let path = entry.path();
            if path.extension().is_none_or(|e| e != "zbot") {
                continue;
            }
            let file = std::fs::read(&path).unwrap();
            let p = verify_package(parse_package(&file).unwrap(), true).unwrap();
            let name = path.file_name().unwrap().to_string_lossy().into_owned();
            let id: String = format!("b{seen}");
            let caps = Capabilities {
                message_content: true,
                members: true,
                presence: true,
                timers: true,
                attachments: true,
                voice: true,
                dms: true,
                storage_bytes: 1 << 20,
                network: vec!["*".to_owned()],
                local_network: vec!["127.0.0.1:8787".to_owned()],
            };
            let grants = Grants {
                permissions: u64::MAX,
                capabilities: caps,
            };
            let limits = Limits {
                cpu_ms_per_call: 20_000,
                memory_bytes: 256 << 20,
                ..Limits::default()
            };
            runtime
                .load(
                    &id,
                    &p.component,
                    grants,
                    limits,
                    Box::new(Link),
                    Vec::new(),
                )
                .unwrap_or_else(|e| panic!("{name} ({}): {e}", p.header.world));
            loop {
                match reports.recv_timeout(Duration::from_secs(120)).expect(&name) {
                    RuntimeReport::Started { bot_id } if bot_id == id => break,
                    RuntimeReport::Trapped { bot_id, error } if bot_id == id => {
                        panic!("{name} ({}): {error}", p.header.world)
                    }
                    _ => {}
                }
            }
            eprintln!("{name} ({}) started", p.header.world);
            runtime.unload(&id);
            seen += 1;
        }
    }
    assert!(seen > 0, "no packages in {dirs}");
}
