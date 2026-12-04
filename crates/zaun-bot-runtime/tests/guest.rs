//! End-to-end tests with a real guest component (`tests/guests/echo`). Building the guest
//! needs the `wasm32-wasip2` target, so they run only with `ZAUN_BOT_GUEST_TESTS=1`.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use serde_json::{Value, json};
use zaun_bot_runtime::{
    BotInput, Capabilities, Grants, HostLink, Limits, Runtime, RuntimeConfig, RuntimeReport,
    VoiceNotice,
};

/// Every command the bot sent: (type, body).
type Sent = Arc<Mutex<Vec<(String, Value)>>>;

struct MockLink(Sent);

impl HostLink for MockLink {
    fn command(&self, kind: &str, _channel: Option<&str>, body: String) -> Result<String, String> {
        let body: Value = serde_json::from_str(&body).unwrap();
        // A slow engine answer: waiting on the host does not count against the CPU limit.
        let slow = body["interaction_id"] == "wait";
        self.0.lock().unwrap().push((kind.to_owned(), body));
        if slow {
            std::thread::sleep(Duration::from_millis(400));
        }
        Ok(match kind {
            "command.set" => json!({"commands": [{"command_id": "AAAAAAAAAAAAAAAAAAAAAQ", "type": 1, "name": "ping"}]}),
            _ => json!({"message_id": "m1"}),
        }
        .to_string())
    }
    fn upload(&self, _: &str, _: &str, _: &str, _: Vec<u8>) -> Result<String, String> {
        Err(r#"{"code":"UNSUPPORTED_FEATURE"}"#.to_owned())
    }
}

fn enabled() -> bool {
    std::env::var("ZAUN_BOT_GUEST_TESTS").is_ok_and(|v| v == "1")
}

/// Builds the guest once per test process.
fn guest() -> &'static [u8] {
    static BYTES: OnceLock<Vec<u8>> = OnceLock::new();
    BYTES.get_or_init(|| {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR"));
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
    })
}

struct Bot {
    runtime: Runtime,
    sent: Sent,
    _dir: tempfile::TempDir,
}

fn start(caps: Capabilities, limits: Limits) -> Bot {
    let dir = tempfile::tempdir().unwrap();
    let runtime = Runtime::start(RuntimeConfig {
        cache_dir: None,
        storage_dir: PathBuf::from(dir.path()),
        ..RuntimeConfig::default()
    })
    .unwrap();
    let sent: Sent = Arc::default();
    let grants = Grants {
        permissions: 0,
        capabilities: caps,
    };
    runtime
        .load(
            "bot1",
            guest(),
            grants,
            limits,
            Box::new(MockLink(Arc::clone(&sent))),
            Vec::new(),
        )
        .unwrap();
    Bot {
        runtime,
        sent,
        _dir: dir,
    }
}

fn interaction(id: &str, kind: u64, name: &str) -> BotInput {
    let v = json!({
        "interaction_id": id, "type": kind, "bot_id": "bot1", "channel_id": "c1",
        "member": {"member_id": "u1", "display_name": "u", "role_ids": [], "joined_at": 0},
        "app_permissions": "0",
        "data": {"command_id": "x", "name": name, "type": 1,
                 "options": [{"name": "q", "type": 4, "value": "1", "focused": true}]},
        "created_at": 0
    });
    BotInput::Interaction(v.to_string())
}

impl Bot {
    /// Waits until a sent command matches.
    fn wait_sent(&self, pred: impl Fn(&str, &Value) -> bool) -> Value {
        for _ in 0..200 {
            if let Some((_, b)) = self.sent.lock().unwrap().iter().find(|(k, b)| pred(k, b)) {
                return b.clone();
            }
            std::thread::sleep(Duration::from_millis(25));
        }
        panic!("command not sent: {:?}", self.sent.lock().unwrap());
    }

    fn reply(&self, id: &str, name: &str) -> String {
        self.runtime
            .deliver("bot1", interaction(id, 2, name))
            .unwrap();
        let b = self.wait_sent(|k, b| k == "interaction.respond" && b["interaction_id"] == id);
        b["data"]["content"].as_str().unwrap_or_default().to_owned()
    }

    fn wait_report(&self, pred: impl Fn(&RuntimeReport) -> bool) -> RuntimeReport {
        let rx = self.runtime.reports();
        loop {
            let r = rx.recv_timeout(Duration::from_secs(15)).expect("report");
            if pred(&r) {
                return r;
            }
        }
    }
}

#[test]
fn guest_end_to_end() {
    if !enabled() {
        eprintln!("skipped: set ZAUN_BOT_GUEST_TESTS=1");
        return;
    }
    let caps = Capabilities {
        storage_bytes: 100,
        timers: true,
        ..Capabilities::default()
    };
    let bot = start(
        caps,
        Limits {
            cpu_ms_per_call: 4_000,
            ..Limits::default()
        },
    );
    let set = bot.wait_sent(|k, _| k == "command.set");
    assert_eq!(set["commands"][0]["name"], "ping");
    assert_eq!(bot.reply("i1", "ping"), "pong");
    assert_eq!(bot.reply("i2", "fs"), "denied");
    assert_eq!(bot.reply("i3", "store"), "true:1");
    assert_eq!(bot.reply("i4", "fetch"), "not-granted");
    assert_eq!(bot.reply("i5", "timer"), "scheduled");
    bot.wait_report(|r| matches!(r, RuntimeReport::Log { line, .. } if line == "timer t"));
    // Voice (ADR-0020): refused without the capability; notices reach on-voice-event.
    assert_eq!(bot.reply("i5v", "voice"), "NOT_GRANTED");
    bot.runtime
        .deliver(
            "bot1",
            BotInput::Voice(VoiceNotice::TrackStart(Some("intro".to_owned()))),
        )
        .unwrap();
    bot.wait_report(|r| matches!(r, RuntimeReport::Log { line, .. } if line == "track intro"));
    // Autocomplete is answered with on-autocomplete's choices (type 8).
    bot.runtime
        .deliver("bot1", interaction("i6", 4, "ping"))
        .unwrap();
    let ac = bot.wait_sent(|k, b| k == "interaction.respond" && b["interaction_id"] == "i6");
    assert_eq!(ac["type"], 8);
    assert_eq!(ac["data"]["choices"][0]["value"], 1);
    // A handler still running at 2.5 s is deferred, and its answer becomes an edit.
    bot.runtime
        .deliver("bot1", interaction("i7", 2, "slow"))
        .unwrap();
    bot.wait_report(|r| matches!(r, RuntimeReport::AutoDeferred { interaction_id, .. } if interaction_id == "i7"));
    let deferred = bot.wait_sent(|k, b| k == "interaction.respond" && b["interaction_id"] == "i7");
    assert_eq!(deferred["type"], 5);
    let edit =
        bot.wait_sent(|k, b| k == "interaction.original.edit" && b["interaction_id"] == "i7");
    assert_eq!(edit["content"], "late");
}

#[test]
fn guest_limits_trap_and_crash_loops_disable() {
    if !enabled() {
        return;
    }
    let bot = start(
        Capabilities::default(),
        Limits {
            cpu_ms_per_call: 100,
            ..Limits::default()
        },
    );
    assert_eq!(bot.reply("a", "store"), "false:0");
    assert_eq!(bot.reply("wait", "ping"), "pong");
    let reports = bot.runtime.reports();
    while let Ok(r) = reports.recv_timeout(Duration::from_millis(600)) {
        assert!(
            !matches!(r, RuntimeReport::Trapped { .. }),
            "a host wait counted as CPU: {r:?}"
        );
    }
    bot.runtime
        .deliver("bot1", interaction("b", 2, "oom"))
        .unwrap();
    bot.wait_report(|r| matches!(r, RuntimeReport::Trapped { .. }));
    for n in 0..40 {
        let _ = bot
            .runtime
            .deliver("bot1", interaction(&format!("s{n}"), 2, "spin"));
        std::thread::sleep(Duration::from_millis(300));
        if bot
            .runtime
            .deliver("bot1", interaction("probe", 2, "ping"))
            .is_err()
        {
            break;
        }
    }
    bot.wait_report(|r| matches!(r, RuntimeReport::Disabled { .. }));
}
