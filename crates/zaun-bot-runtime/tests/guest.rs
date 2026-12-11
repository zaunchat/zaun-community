//! End-to-end tests with a real guest component (`tests/guests/echo`, and one per newer
//! contract; `guest_v5` for 0.5.0, `guest_v6` for 0.6.0, `guest_channels` for 1.0.0,
//! `guest_admin11` for 1.1.0, `guest_members12` for 1.2.0's `event-members` export).
//! Building the guest needs the `wasm32-wasip2` target, so they run only with
//! `ZAUN_BOT_GUEST_TESTS=1`.
#![allow(clippy::unwrap_used, clippy::expect_used)]
#![allow(clippy::disallowed_methods, reason = "a test measures real time")]

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use serde_json::{Value, json};
use zaun_bot_runtime::{
    BotInput, Capabilities, Grants, HostLink, Limits, LoopMode, Runtime, RuntimeConfig,
    RuntimeReport, VoiceNotice, VoiceOp, VoiceReply, VoiceState, VoiceStatus,
};

#[path = "guest_admin11/mod.rs"]
mod guest_admin11;
#[path = "guest_channels/mod.rs"]
mod guest_channels;
#[path = "guest_members12/mod.rs"]
mod guest_members12;
#[path = "guest_v5/mod.rs"]
mod guest_v5;
#[path = "guest_v6/mod.rs"]
mod guest_v6;

/// Every command the bot sent: (type, body).
type Sent = Arc<Mutex<Vec<(String, Value)>>>;

struct MockLink(Sent);

impl HostLink for MockLink {
    fn command(&self, kind: &str, _channel: Option<&str>, body: String) -> Result<String, String> {
        let body: Value = serde_json::from_str(&body).unwrap();
        // A slow engine answer: waiting on the host does not count against the CPU limit.
        let slow = body["interaction_id"] == "wait";
        // An answer that takes long: the bot's call is still running when it is unloaded.
        let stuck = body["interaction_id"] == "block";
        self.0.lock().unwrap().push((kind.to_owned(), body));
        if slow {
            std::thread::sleep(Duration::from_millis(400));
        }
        if stuck {
            std::thread::sleep(Duration::from_secs(3));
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
    fn voice(&self, op: VoiceOp) -> Result<VoiceReply, String> {
        match op {
            VoiceOp::State => Ok(VoiceReply::State(VoiceState {
                channel: Some("vc1".into()),
                status: VoiceStatus::Playing,
                current: Some("song".into()),
                queued: Vec::new(),
                loop_mode: LoopMode::Off,
                position_ms: 1_500,
                duration_ms: Some(3_000),
                participants: vec!["p1".into(), "p2".into()],
            })),
            _ => Err(r#"{"code":"UNSUPPORTED"}"#.to_owned()),
        }
    }
}

fn enabled() -> bool {
    std::env::var("ZAUN_BOT_GUEST_TESTS").is_ok_and(|v| v == "1")
}

/// The 0.1.0 guest, built once per test process.
fn guest() -> &'static [u8] {
    static BYTES: OnceLock<Vec<u8>> = OnceLock::new();
    BYTES.get_or_init(|| build("echo"))
}

/// The 0.2.0 guest.
fn guest_v2() -> &'static [u8] {
    static BYTES: OnceLock<Vec<u8>> = OnceLock::new();
    BYTES.get_or_init(|| build("echo2"))
}

/// The 0.3.0 guest.
fn guest_v3() -> &'static [u8] {
    static BYTES: OnceLock<Vec<u8>> = OnceLock::new();
    BYTES.get_or_init(|| build("echo3"))
}

fn build(name: &str) -> Vec<u8> {
    {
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
                .arg(dir.join(format!("tests/guests/{name}/Cargo.toml")))
                .arg("--target-dir")
                .arg(&target)
                .status()
                .unwrap();
        assert!(status.success(), "guest build failed");
        let file = format!("wasm32-wasip2/release/zaun_bot_test_{name}.wasm");
        std::fs::read(target.join(file)).unwrap()
    }
}

struct Bot {
    runtime: Runtime,
    sent: Sent,
    _dir: tempfile::TempDir,
}

fn start(caps: Capabilities, limits: Limits) -> Bot {
    start_with(guest(), caps, limits, Vec::new())
}

fn start_with(
    component: &[u8],
    caps: Capabilities,
    limits: Limits,
    config: Vec<(String, String)>,
) -> Bot {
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
            component,
            grants,
            limits,
            Box::new(MockLink(Arc::clone(&sent))),
            config,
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
        "member": {"member_id": "u1", "display_name": "u", "role_ids": [], "joined_at": 0,
                   "voice_channel_id": "vc1"},
        "app_permissions": "0",
        "data": {"command_id": "x", "name": name, "type": 1,
                 "options": [{"name": "q", "type": 4, "value": "1", "focused": true}]},
        "created_at": 0
    });
    BotInput::Interaction(v.to_string())
}

/// Waits until a command in `sent` matches.
fn wait_for(sent: &Sent, pred: impl Fn(&str, &Value) -> bool) -> Value {
    for _ in 0..200 {
        if let Some((_, b)) = sent.lock().unwrap().iter().find(|(k, b)| pred(k, b)) {
            return b.clone();
        }
        std::thread::sleep(Duration::from_millis(25));
    }
    panic!("command not sent: {:?}", sent.lock().unwrap());
}

impl Bot {
    /// Waits until a sent command matches.
    fn wait_sent(&self, pred: impl Fn(&str, &Value) -> bool) -> Value {
        wait_for(&self.sent, pred)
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
    slow_handlers_are_deferred_privately(&bot);
}

/// A handler still running at 2.5 s is deferred ephemerally (audit A2): nothing reaches the
/// channel before the bot says whether its answer is private.
fn slow_handlers_are_deferred_privately(bot: &Bot) {
    let sent_of = |id: &str| -> Vec<(String, Value)> {
        let all = bot.sent.lock().unwrap();
        all.iter()
            .filter(|(_, b)| b["interaction_id"] == id)
            .cloned()
            .collect()
    };
    // A public answer: a follow-up, then the ephemeral loading message goes.
    bot.runtime
        .deliver("bot1", interaction("i7", 2, "slow"))
        .unwrap();
    bot.wait_report(|r| matches!(r, RuntimeReport::AutoDeferred { interaction_id, .. } if interaction_id == "i7"));
    bot.wait_sent(|k, b| k == "interaction.original.delete" && b["interaction_id"] == "i7");
    let calls = sent_of("i7");
    let kinds: Vec<&str> = calls.iter().map(|(k, _)| k.as_str()).collect();
    assert_eq!(
        kinds,
        [
            "interaction.respond",
            "interaction.followup",
            "interaction.original.delete"
        ]
    );
    assert_eq!(calls[0].1["type"], 5);
    assert_eq!(calls[0].1["data"]["flags"], 64);
    assert_eq!(calls[1].1["content"], "late");
    // An ephemeral answer edits the ephemeral loading message.
    bot.runtime
        .deliver("bot1", interaction("i8", 2, "secret"))
        .unwrap();
    let edit =
        bot.wait_sent(|k, b| k == "interaction.original.edit" && b["interaction_id"] == "i8");
    assert_eq!(edit["content"], "hush");
    assert_eq!(edit["flags"], 64);
    let kinds: Vec<String> = sent_of("i8").into_iter().map(|(k, _)| k).collect();
    assert_eq!(kinds, ["interaction.respond", "interaction.original.edit"]);
    // A component click is deferred invisibly; a late message is a follow-up, never an edit
    // of the message holding the component.
    let click = json!({
        "interaction_id": "i9", "type": 3, "bot_id": "bot1", "channel_id": "c1",
        "member": {"member_id": "u1", "display_name": "u", "role_ids": [], "joined_at": 0},
        "app_permissions": "0",
        "data": {"custom_id": "slow", "component_type": 2},
        "created_at": 0
    });
    bot.runtime
        .deliver("bot1", BotInput::Interaction(click.to_string()))
        .unwrap();
    let follow = bot.wait_sent(|k, b| k == "interaction.followup" && b["interaction_id"] == "i9");
    assert_eq!(follow["content"], "clicked");
    let calls = sent_of("i9");
    assert_eq!(calls[0].0, "interaction.respond");
    assert_eq!(calls[0].1["type"], 6);
    assert_eq!(calls.len(), 2, "{calls:?}");
}

/// A DM the bot did not subscribe to `dm.created` for is still known to the runtime: a
/// message in it says `is-dm` (audit L3).
#[test]
fn a_new_dm_is_tracked_without_a_subscription() {
    if !enabled() {
        return;
    }
    let bot = start(Capabilities::default(), Limits::default());
    bot.wait_sent(|k, _| k == "command.set");
    let created = json!({"type": "dm.created", "body": {"channel_id": "D1"}});
    bot.runtime
        .deliver("bot1", BotInput::Track(created.to_string()))
        .unwrap();
    let message = json!({"type": "message.created", "channel_id": "D1", "body": {
        "message_id": "m", "author_id": "u1", "content": "hi", "embeds": [],
        "attachments": [], "mentions": {"everyone": false, "members": [], "roles": []}}});
    bot.runtime
        .deliver("bot1", BotInput::Event(message.to_string()))
        .unwrap();
    bot.wait_report(
        |r| matches!(r, RuntimeReport::Log { line, .. } if line == "saw hi (dm: true)"),
    );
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

#[test]
fn a_0_2_0_guest_gets_config_voice_state_and_new_calls() {
    if !enabled() {
        return;
    }
    let caps = Capabilities {
        voice: true,
        ..Capabilities::default()
    };
    let limits = Limits {
        cpu_ms_per_call: 4_000,
        ..Limits::default()
    };
    let config = vec![(
        "media_server".to_owned(),
        "http://127.0.0.1:8787".to_owned(),
    )];
    let bot = start_with(guest_v2(), caps, limits, config);
    bot.wait_sent(|k, _| k == "command.set");
    assert_eq!(bot.reply("a", "ping"), "pong vc1");
    assert_eq!(
        bot.reply("b", "config"),
        "media_server=http://127.0.0.1:8787"
    );
    // A change arrives without a restart.
    bot.runtime
        .configure("bot1", vec![("media_server".into(), "http://x".into())])
        .unwrap();
    bot.wait_report(
        |r| matches!(r, RuntimeReport::Log { line, .. } if line == "config media_server=http://x"),
    );
    assert_eq!(bot.reply("c", "config"), "media_server=http://x");
    assert_eq!(bot.reply("d", "voice"), "p1+p2 true 1500 Some(3000)");
    // A host without the features answers UNSUPPORTED; volume above 200 is refused first.
    assert_eq!(
        bot.reply("e", "queue"),
        "UNSUPPORTED UNSUPPORTED UNSUPPORTED UNSUPPORTED BAD_REQUEST"
    );
    assert_eq!(bot.reply("f", "audio"), "UNSUPPORTED");
    bot.runtime
        .deliver("bot1", BotInput::Voice(VoiceNotice::QueueEnded))
        .unwrap();
    bot.wait_report(|r| matches!(r, RuntimeReport::Log { line, .. } if line == "queue ended"));
}

/// `channel.updated` for `c1` with a retention of a day and no count limit.
fn retention_event() -> BotInput {
    BotInput::Event(
        json!({"type": "channel.updated", "channel_id": "c1", "sequence": 1, "timestamp": 2,
            "body": {"channel_id": "c1", "name": "logs", "kind": {"t": "text"}, "position": 0,
                "retention": {"max_age_s": 86_400, "max_count": null}}})
        .to_string(),
    )
}

#[test]
fn a_0_3_0_guest_sees_a_channels_retention_and_older_guests_still_run() {
    if !enabled() {
        return;
    }
    let limits = Limits {
        cpu_ms_per_call: 4_000,
        ..Limits::default()
    };
    let bot = start_with(guest_v3(), Capabilities::default(), limits, Vec::new());
    bot.wait_sent(|k, _| k == "command.set");
    bot.runtime.deliver("bot1", retention_event()).unwrap();
    bot.wait_report(
        |r| matches!(r, RuntimeReport::Log { line, .. } if line == "retention c1 Some((Some(86400), None))"),
    );
    assert!(bot.reply("a", "ping").starts_with("pong"));
    // The 0.2.0 and 0.1.0 shapes of the same event leave the retention out.
    for bytes in [guest_v2(), guest()] {
        let old = start_with(bytes, Capabilities::default(), limits, Vec::new());
        old.wait_sent(|k, _| k == "command.set");
        old.runtime.deliver("bot1", retention_event()).unwrap();
        assert!(old.reply("b", "ping").starts_with("pong"));
    }
}

#[test]
fn a_0_1_0_guest_restarts_for_config_and_skips_new_voice_events() {
    if !enabled() {
        return;
    }
    let bot = start(Capabilities::default(), Limits::default());
    bot.wait_report(|r| matches!(r, RuntimeReport::Started { .. }));
    bot.runtime
        .deliver("bot1", BotInput::Voice(VoiceNotice::QueueEnded))
        .unwrap();
    bot.runtime
        .configure("bot1", vec![("k".into(), "v".into())])
        .unwrap();
    // Restarted (not trapped) so init sees the values.
    let r = bot.wait_report(|r| {
        matches!(
            r,
            RuntimeReport::Started { .. } | RuntimeReport::Trapped { .. }
        )
    });
    assert!(matches!(r, RuntimeReport::Started { .. }), "{r:?}");
    assert_eq!(bot.reply("p", "ping"), "pong");
}

#[test]
fn every_call_has_a_wall_clock_cap() {
    if !enabled() {
        return;
    }
    // Host waits do not count as CPU time, so a loop of quick host calls takes several
    // seconds to spend 900 ms of CPU; the 1 s wall-clock cap stops it first.
    let bot = start(
        Capabilities::default(),
        Limits {
            cpu_ms_per_call: 900,
            wall_ms_per_call: 1_000,
            ..Limits::default()
        },
    );
    bot.wait_report(|r| matches!(r, RuntimeReport::Started { .. }));
    let at = std::time::Instant::now();
    bot.runtime
        .deliver("bot1", interaction("h", 2, "hammer"))
        .unwrap();
    bot.wait_report(|r| matches!(r, RuntimeReport::Trapped { .. }));
    assert!(at.elapsed() < Duration::from_secs(2), "{:?}", at.elapsed());
}

fn logged(bot: &Bot, line: &str, wait: Duration) -> usize {
    let rx = bot.runtime.reports();
    let mut n = 0;
    while let Ok(r) = rx.recv_timeout(wait) {
        if matches!(&r, RuntimeReport::Log { line: l, .. } if l == line) {
            n += 1;
        }
    }
    n
}

#[test]
fn edits_and_updates_clear_with_empty_lists() {
    if !enabled() {
        return;
    }
    let limits = Limits {
        cpu_ms_per_call: 4_000,
        ..Limits::default()
    };
    let bot = start_with(guest_v2(), Capabilities::default(), limits, Vec::new());
    bot.wait_sent(|k, _| k == "command.set");
    // A click answered with `update_message(text alone)` removes the buttons and embeds.
    let click = json!({
        "interaction_id": "k", "type": 3, "bot_id": "bot1", "channel_id": "c1",
        "member": {"member_id": "u1", "display_name": "u", "role_ids": [], "joined_at": 0},
        "app_permissions": "0", "data": {"custom_id": "b", "component_type": 2},
        "created_at": 0
    });
    bot.runtime
        .deliver("bot1", BotInput::Interaction(click.to_string()))
        .unwrap();
    let r = bot.wait_sent(|k, b| k == "interaction.respond" && b["interaction_id"] == "k");
    assert_eq!(r["type"], 7);
    assert_eq!(r["data"]["content"], "cleared");
    assert_eq!(r["data"]["components"], json!([]));
    assert_eq!(r["data"]["embeds"], json!([]));
    // So does `message.edit`; the message keeps its files.
    bot.runtime
        .deliver("bot1", interaction("e", 2, "edit"))
        .unwrap();
    let e = bot.wait_sent(|k, _| k == "message.edit");
    assert_eq!(e["content"], "edited");
    assert_eq!(e["components"], json!([]));
    assert_eq!(e["embeds"], json!([]));
    assert!(e.get("attachments").is_none(), "{e}");
    // A new message still leaves empty lists out.
    let sent = bot.wait_sent(|k, b| k == "interaction.respond" && b["interaction_id"] == "e");
    assert!(sent["data"].get("components").is_none(), "{sent}");
}

#[test]
fn a_restarted_instance_hears_ready_first_again() {
    if !enabled() {
        return;
    }
    let limits = Limits {
        cpu_ms_per_call: 4_000,
        ..Limits::default()
    };
    let bot = start_with(guest_v2(), Capabilities::default(), limits, Vec::new());
    bot.wait_sent(|k, _| k == "command.set");
    let ready = json!({"type": "bot.ready",
        "body": {"bot_id": "bot1", "member_id": "me", "community_id": "c"}});
    bot.runtime
        .deliver("bot1", BotInput::Event(ready.to_string()))
        .unwrap();
    bot.wait_report(|r| matches!(r, RuntimeReport::Log { line, .. } if line == "ready me"));
    bot.runtime
        .deliver("bot1", interaction("t", 2, "trap"))
        .unwrap();
    bot.wait_report(|r| matches!(r, RuntimeReport::Trapped { .. }));
    // Past the backoff, the next input starts a new instance, which hears ready first.
    std::thread::sleep(Duration::from_secs(1));
    assert_eq!(bot.reply("p", "ping"), "pong vc1");
    assert_eq!(logged(&bot, "ready me", Duration::from_millis(300)), 1);
}

#[test]
fn unloading_never_waits_for_the_bot_and_a_reload_follows_it() {
    if !enabled() {
        return;
    }
    let limits = Limits {
        cpu_ms_per_call: 4_000,
        ..Limits::default()
    };
    let bot = start_with(guest_v2(), Capabilities::default(), limits, Vec::new());
    bot.wait_sent(|k, _| k == "command.set");
    // The bot is inside a call whose answer takes 3 s, with more inputs queued behind it.
    bot.runtime
        .deliver("bot1", interaction("block", 2, "ping"))
        .unwrap();
    bot.wait_sent(|k, b| k == "interaction.respond" && b["interaction_id"] == "block");
    for n in 0..5 {
        bot.runtime
            .deliver("bot1", interaction(&format!("q{n}"), 2, "ping"))
            .unwrap();
    }
    let at = std::time::Instant::now();
    bot.runtime.unload("bot1");
    assert!(
        at.elapsed() < Duration::from_millis(200),
        "{:?}",
        at.elapsed()
    );
    assert!(
        bot.runtime
            .deliver("bot1", interaction("x", 2, "ping"))
            .is_err()
    );
    // The same bot loads again at once; it starts after the old instance's last call.
    let sent: Sent = Arc::default();
    let at = std::time::Instant::now();
    bot.runtime
        .load(
            "bot1",
            guest_v2(),
            Grants::default(),
            limits,
            Box::new(MockLink(Arc::clone(&sent))),
            Vec::new(),
        )
        .unwrap();
    assert!(
        at.elapsed() < Duration::from_millis(200),
        "{:?}",
        at.elapsed()
    );
    bot.runtime
        .deliver("bot1", interaction("n", 2, "ping"))
        .unwrap();
    wait_for(&sent, |k, b| {
        k == "interaction.respond" && b["interaction_id"] == "n"
    });
    // The inputs queued behind the stuck call were dropped with the old instance.
    let old = bot.sent.lock().unwrap();
    assert!(
        !old.iter().any(|(_, b)| b["interaction_id"]
            .as_str()
            .is_some_and(|i| i.starts_with('q'))),
        "{old:?}"
    );
}

#[test]
fn a_component_that_does_not_compile_disables_the_bot_without_blocking_the_caller() {
    if !enabled() {
        return;
    }
    let bot = start(Capabilities::default(), Limits::default());
    bot.wait_report(|r| matches!(r, RuntimeReport::Started { .. }));
    bot.runtime
        .load(
            "bot2",
            b"not a component",
            Grants::default(),
            Limits::default(),
            Box::new(MockLink(Arc::default())),
            Vec::new(),
        )
        .unwrap();
    let r = bot
        .wait_report(|r| matches!(r, RuntimeReport::Disabled { bot_id, .. } if bot_id == "bot2"));
    assert!(
        matches!(&r, RuntimeReport::Disabled { reason, .. } if reason.starts_with("invalid component")),
        "{r:?}"
    );
    assert_eq!(bot.reply("p", "ping"), "pong");
}
