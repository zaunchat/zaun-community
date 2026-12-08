//! `zaun-host dev` end to end over its JSON-lines protocol, with the runtime's real `echo`
//! guest: the session starts with its community and members, `/ping` is answered, a member's
//! post reaches the bot, and a reload keeps the bot's storage. Building the guest needs
//! `wasm32-wasip2`, so this runs only with `ZAUN_BOT_GUEST_TESTS=1`.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::Duration;

use crossbeam_channel::{Receiver, Sender, unbounded};
use serde_json::{Value, json};

use super::{DevOptions, run};
use crate::runtime::bot_e2e_tests::{enabled, guest, package_of};

const WAIT: Duration = Duration::from_secs(30);

/// Collects written lines as JSON values.
struct Lines(Sender<Value>, Vec<u8>);

impl Write for Lines {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.1.extend_from_slice(buf);
        while let Some(at) = self.1.iter().position(|b| *b == b'\n') {
            let line: Vec<u8> = self.1.drain(..=at).collect();
            let v = serde_json::from_slice(&line).expect("a JSON line");
            let _ = self.0.send(v);
        }
        Ok(buf.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// A dev session in a thread, fed and read through channels.
struct Dev {
    asked: u64,
    input: Option<Sender<String>>,
    output: Receiver<Value>,
    seen: Vec<Value>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Dev {
    fn start(bot: PathBuf, data: Option<PathBuf>) -> Self {
        let (input, lines) = unbounded();
        let (tx, output) = unbounded();
        let opts = DevOptions {
            bot,
            config: Vec::new(),
            data,
        };
        let thread = std::thread::spawn(move || {
            let mut out = Lines(tx, Vec::new());
            run(&opts, &lines, &mut out).unwrap();
        });
        Self {
            asked: 0,
            input: Some(input),
            output,
            seen: Vec::new(),
            thread: Some(thread),
        }
    }

    fn send(&self, v: &Value) {
        self.input.as_ref().unwrap().send(v.to_string()).unwrap();
    }

    /// The first line (since the session began) matching `pred`.
    fn wait(&mut self, pred: impl Fn(&Value) -> bool) -> Value {
        if let Some(v) = self.seen.iter().find(|v| pred(v)) {
            return v.clone();
        }
        loop {
            let v = self
                .output
                .recv_timeout(WAIT)
                .unwrap_or_else(|_| panic!("not seen; got {:#?}", self.seen));
            self.seen.push(v.clone());
            if pred(&v) {
                return v;
            }
        }
    }

    /// Sends request `v` with a new id naming `what`; its reply.
    fn ask(&mut self, what: &str, mut v: Value) -> Value {
        self.asked += 1;
        let id = format!("{what}-{}", self.asked);
        v["id"] = json!(id);
        self.send(&v);
        let reply = self.wait(|l| l["reply"]["id"] == id);
        reply["reply"].clone()
    }

    /// Runs `/name` as "you"; the bot's answer in #general.
    fn slash(&mut self, name: &str) -> Value {
        let reply = self.ask(name, json!({"command": {"name": name}}));
        assert_eq!(reply["ok"], true, "{reply}");
        let interaction = reply["result"]["interaction_id"].clone();
        self.wait(|l| {
            l["event"]["to"] == "you"
                && l["event"]["event"]["type"] == "message.created"
                && l["event"]["event"]["body"]["interaction_metadata"]["interaction_id"]
                    == interaction
        })["event"]
            .clone()
    }

    fn stop(mut self) {
        drop(self.input.take());
        self.thread.take().unwrap().join().unwrap();
    }
}

fn write(dir: &Path, name: &str, bytes: &[u8]) -> PathBuf {
    let path = dir.join(name);
    std::fs::write(&path, bytes).unwrap();
    path
}

#[test]
fn the_dev_host_starts_and_the_bot_answers_ping_through_the_protocol() {
    if !enabled() {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let bot = write(dir.path(), "echo.wasm", &guest("echo"));
    let mut dev = Dev::start(bot, None);

    let ready = dev.wait(|l| l.get("ready").is_some())["ready"].clone();
    for ch in ["general", "moderation", "voice"] {
        assert!(ready["channels"][ch].is_string(), "{ready}");
    }
    assert!(ready["members"]["you"].is_string(), "{ready}");
    assert!(ready["members"]["tester"].is_string(), "{ready}");
    assert_eq!(ready["bot"]["state"], "enabled", "{ready}");
    assert_eq!(ready["bot"]["app_id"], "dev.local.echo");
    let data = PathBuf::from(ready["data"].as_str().unwrap());
    assert!(data.join(super::MARKER).is_file());

    let pong = dev.slash("ping");
    assert_eq!(pong["event"]["body"]["content"], "pong");
    assert_eq!(pong["channel"], "general");
    assert_eq!(pong["author"], "echo");

    // The tester's post reaches "you" and the bot (which logs it).
    let said = dev.ask(
        "say",
        json!({"say": {"as": "tester", "channel": "#moderation", "text": "hello"}}),
    );
    assert_eq!(said["ok"], true, "{said}");
    dev.wait(|l| {
        l["event"]["to"] == "you"
            && l["event"]["author"] == "tester"
            && l["event"]["channel"] == "moderation"
            && l["event"]["event"]["body"]["content"] == "hello"
    });
    dev.wait(|l| {
        l["log"]["line"]
            .as_str()
            .is_some_and(|t| t.starts_with("saw hello"))
    });

    // Errors come back as replies; the session goes on.
    let bad = dev.ask("bad", json!({"command": {"name": "nope"}}));
    assert_eq!(bad["ok"], false);
    dev.stop();
    // The temporary folder went with the session.
    assert!(!data.exists());
}

#[test]
fn a_reload_swaps_the_bot_and_keeps_its_storage() {
    if !enabled() {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let component = guest("echo");
    // First without storage: `count` cannot keep anything.
    let bot = write(
        dir.path(),
        "echo.zbot",
        &package_of(&component, "0.1.0", "1.0.0", &json!({})),
    );
    let data = dir.path().join("state");
    let mut dev = Dev::start(bot.clone(), Some(data.clone()));
    let ready = dev.wait(|l| l.get("ready").is_some())["ready"].clone();
    assert_eq!(ready["bot"]["version"], "1.0.0-dev.1");
    let bot_id = ready["bot"]["bot_id"].clone();
    assert_eq!(dev.slash("count")["event"]["body"]["content"], "1");
    assert_eq!(dev.slash("count")["event"]["body"]["content"], "1");

    // A build asking for storage: granted without asking, and the same bot.
    let caps = json!({"storage_bytes": 4096});
    write(
        dir.path(),
        "echo.zbot",
        &package_of(&component, "0.1.0", "1.0.0", &caps),
    );
    let reloaded = dev.ask("reload", json!({"reload": bot.to_str().unwrap()}));
    assert_eq!(reloaded["ok"], true, "{reloaded}");
    assert_eq!(reloaded["result"]["version"], "1.0.0-dev.2");
    assert_eq!(reloaded["result"]["bot_id"], bot_id);
    assert_eq!(reloaded["result"]["state"], "enabled", "{reloaded}");
    assert_eq!(reloaded["result"]["capabilities"]["storage_bytes"], 4096);
    assert_eq!(dev.slash("count")["event"]["body"]["content"], "1");
    assert_eq!(dev.slash("count")["event"]["body"]["content"], "2");

    // The same build again: still an update of the same bot, and its storage stays.
    let reloaded = dev.ask("reload", json!({"reload": bot.to_str().unwrap()}));
    assert_eq!(reloaded["result"]["version"], "1.0.0-dev.3", "{reloaded}");
    assert_eq!(reloaded["result"]["bot_id"], bot_id);
    assert_eq!(dev.slash("count")["event"]["body"]["content"], "3");

    // Another app is refused: reloading never replaces the bot under development.
    let other = write(dir.path(), "other.wasm", &component);
    let refused = dev.ask("other", json!({"reload": other.to_str().unwrap()}));
    assert_eq!(refused["ok"], false, "{refused}");
    let why = refused["error"]["message"].as_str().unwrap();
    assert!(why.contains("app_id changed"), "{why}");
    assert_eq!(dev.slash("count")["event"]["body"]["content"], "4");
    // An unknown member is refused, not taken for "you".
    let nobody = dev.ask("nobody", json!({"say": {"as": "mallory", "text": "hi"}}));
    assert_eq!(nobody["ok"], false, "{nobody}");
    dev.stop();
    // `--data` is kept, marked as a dev folder.
    assert!(data.join(super::MARKER).is_file());
}
