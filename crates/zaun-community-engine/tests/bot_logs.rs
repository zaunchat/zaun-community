//! `bot.logs` (specification §8.13): the per-bot ring of log entries, its bounds, the host's
//! own notes, who may read it, paging, and its end with the bot.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use crate::ix_support;
use crate::support;

use ix_support::{World, err};
use serde_json::{Value, json};
use support::ok;
use zaun_community_engine::clock::Clock;
use zaun_community_engine::repo::bot_logs::{KEEP, MAX_AGE_MS, NewEntry};
use zaun_community_protocol::command::bot::{LogKind, LogLevel};

const OWNER: usize = 2;
const PERSON: usize = 1;

fn line(w: &World, text: &str, level: LogLevel) -> (zaun_community_protocol::ids::BotId, NewEntry) {
    (
        w.bot_id,
        NewEntry {
            at: w.net.clock.now_ms(),
            level,
            kind: None,
            text: text.to_owned(),
        },
    )
}

fn read(w: &mut World, extra: Value) -> Value {
    let mut body = json!({"bot_id": w.bot_id});
    body.as_object_mut()
        .unwrap()
        .extend(extra.as_object().unwrap().clone());
    w.call(OWNER, "bot.logs", body)
}

fn texts(page: &Value) -> Vec<String> {
    page["entries"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["text"].as_str().unwrap().to_owned())
        .collect()
}

fn rows(w: &World) -> i64 {
    let db = rusqlite::Connection::open(&w.net.path).unwrap();
    db.query_row("SELECT count(*) FROM bot_logs", [], |r| r.get(0))
        .unwrap()
}

#[test]
fn the_ring_keeps_the_newest_thousand_and_pages_newest_first() {
    let mut w = World::new();
    let lines: Vec<_> = (0..KEEP + 5)
        .map(|i| line(&w, &format!("line {i}"), LogLevel::Info))
        .collect();
    w.net.engine.bot_logs(&lines);
    assert_eq!(rows(&w), i64::try_from(KEEP).unwrap());
    let mut seen = Vec::new();
    let mut before: Option<String> = None;
    loop {
        let extra = match &before {
            Some(c) => json!({"limit": 200, "before": c}),
            None => json!({"limit": 200}),
        };
        let page = ok(&read(&mut w, extra));
        seen.extend(texts(&page));
        match page["next"].as_str() {
            Some(c) => before = Some(c.to_owned()),
            None => break,
        }
    }
    assert_eq!(seen.len(), KEEP);
    assert_eq!(seen[0], format!("line {}", KEEP + 4));
    assert_eq!(seen.last().unwrap(), "line 5");
    // The default page is 50.
    assert_eq!(texts(&ok(&read(&mut w, json!({})))).len(), 50);
    // A cursor no page gave.
    assert_eq!(err(&read(&mut w, json!({"before": "x"}))), "BAD_REQUEST");
}

#[test]
fn entries_older_than_a_day_go_and_a_restart_keeps_the_rest() {
    let mut w = World::new();
    w.net.engine.bot_logs(&[line(&w, "old", LogLevel::Info)]);
    w.net.clock.advance(MAX_AGE_MS / 2);
    w.net.engine.bot_logs(&[line(&w, "new", LogLevel::Info)]);
    w.net.restart();
    let community = w.fx.owner.community;
    w.fx.owner.hello(&mut w.net, community);
    assert_eq!(texts(&ok(&read(&mut w, json!({})))), ["new", "old"]);
    w.net.advance(MAX_AGE_MS / 2 + 1);
    // Not shown once a day old, and the sweep deletes it.
    assert_eq!(texts(&ok(&read(&mut w, json!({})))), ["new"]);
    w.net.advance(60_000);
    assert_eq!(rows(&w), 1);
}

#[test]
fn the_level_filter_and_the_text_cut() {
    let mut w = World::new();
    let long = "é".repeat(600);
    w.net.engine.bot_logs(&[
        line(&w, "debug", LogLevel::Debug),
        line(&w, "warn", LogLevel::Warn),
        line(&w, &long, LogLevel::Error),
    ]);
    let page = ok(&read(&mut w, json!({"level": "warn"})));
    let got = texts(&page);
    assert_eq!(got.len(), 2);
    assert_eq!(got[1], "warn");
    // 1 KiB at most, cut at a character boundary.
    assert_eq!(got[0].len(), 1_024);
    assert_eq!(page["entries"][0]["level"], "error");
    assert_eq!(page["entries"][0]["source"], "bot");
    assert!(page["entries"][0].get("kind").is_none());
}

#[test]
fn only_the_owner_reads_and_every_read_is_audited() {
    let mut w = World::new();
    w.net.engine.bot_logs(&[line(&w, "secret", LogLevel::Info)]);
    let body = json!({"bot_id": w.bot_id});
    assert_eq!(err(&w.call(PERSON, "bot.logs", body.clone())), "FORBIDDEN");
    // Not even a holder of every management bit but ADMINISTRATOR's.
    let role = ok(&w.call(
        OWNER,
        "role.create",
        json!({"name": "mgr", "permissions": "8"}),
    ));
    let person = w.fx.members[PERSON].member.unwrap();
    ok(&w.call(
        OWNER,
        "member.roles.update",
        json!({"member_id": person, "add": [role["role_id"]], "remove": []}),
    ));
    assert_eq!(err(&w.call(PERSON, "bot.logs", body.clone())), "FORBIDDEN");
    ok(&w.call(OWNER, "bot.logs", body.clone()));
    ok(&w.call(OWNER, "bot.logs", body));
    let audit = ok(&w.call(
        OWNER,
        "audit.list",
        json!({"limit": 10, "action": "bot.logs"}),
    ));
    let entries = audit["entries"].as_array().unwrap();
    assert_eq!(entries.len(), 2);
    let bot_member = w.fx.members[0].member.unwrap();
    assert_eq!(entries[0]["target"]["c"], json!(bot_member));
    // Unknown bot.
    let other = zaun_community_protocol::ids::BotId::random().unwrap();
    assert_eq!(
        err(&w.call(OWNER, "bot.logs", json!({"bot_id": other}))),
        "NOT_FOUND"
    );
}

/// The newest host entry of `kind`.
fn host_entry(w: &mut World, kind: &str) -> Option<Value> {
    let page = ok(&read(w, json!({"limit": 200})));
    page["entries"]
        .as_array()
        .unwrap()
        .iter()
        .find(|e| e["source"] == "host" && e["kind"] == kind)
        .cloned()
}

#[test]
fn the_host_notes_refusals_slow_handlers_and_the_owners_switches() {
    let mut w = World::with_bots();
    // A command the bot may not run.
    let person = w.fx.members[PERSON].member.unwrap();
    assert_eq!(
        err(&w.call(0, "member.kick", json!({"member_id": person}))),
        "FORBIDDEN"
    );
    let refused = host_entry(&mut w, "refused").expect("refusal noted");
    assert!(
        refused["text"]
            .as_str()
            .unwrap()
            .starts_with("member.kick: ")
    );
    assert_eq!(refused["level"], "warn");
    // Someone else's refusal is not the bot's.
    let before = ok(&read(&mut w, json!({"limit": 200})))["entries"]
        .as_array()
        .unwrap()
        .len();
    assert_eq!(
        err(&w.call(PERSON, "member.kick", json!({"member_id": person}))),
        "FORBIDDEN"
    );
    let after = ok(&read(&mut w, json!({"limit": 200})))["entries"]
        .as_array()
        .unwrap()
        .len();
    assert_eq!(after, before);
    // An interaction the (external) bot leaves unanswered is deferred for it.
    let cmds = w.set_commands(json!([{"name": "slow", "description": "Slow"}]));
    w.invoke(PERSON, &cmds[0]["command_id"], json!([]));
    for _ in 0..4 {
        w.net.advance(1_000);
    }
    assert!(host_entry(&mut w, "slow").is_some());
    // The owner disables and enables it.
    ok(&w.call(OWNER, "bot.disable", json!({"bot_id": w.bot_id})));
    let off = host_entry(&mut w, "disabled").unwrap();
    assert_eq!(off["text"], "disabled by the owner");
    ok(&w.call(OWNER, "bot.enable", json!({"bot_id": w.bot_id})));
    assert!(host_entry(&mut w, "enabled").is_some());
}

#[test]
fn runtime_notes_keep_their_kind_and_a_bot_cannot_forge_one() {
    let mut w = World::new();
    let note = (
        w.bot_id,
        NewEntry {
            at: w.net.clock.now_ms(),
            level: LogLevel::Error,
            kind: Some(LogKind::Crash),
            text: "trapped: out of fuel".to_owned(),
        },
    );
    w.net
        .engine
        .bot_logs(&[note, line(&w, "[host] crash", LogLevel::Error)]);
    let page = ok(&read(&mut w, json!({})));
    assert_eq!(page["entries"][0]["source"], "bot");
    assert_eq!(page["entries"][1]["source"], "host");
    assert_eq!(page["entries"][1]["kind"], "crash");
}

#[test]
fn uninstalling_the_bot_purges_its_log() {
    let mut w = World::new();
    w.net.engine.bot_logs(&[line(&w, "bye", LogLevel::Info)]);
    assert_eq!(rows(&w), 1);
    ok(&w.call(OWNER, "bot.remove", json!({"bot_id": w.bot_id})));
    assert_eq!(rows(&w), 0);
    // A late report of the removed bot adds nothing.
    w.net.engine.bot_logs(&[line(&w, "late", LogLevel::Info)]);
    assert_eq!(rows(&w), 0);
    assert!(
        zaun_community_engine::export::HOST_LOCAL.contains(&"bot_logs"),
        "logs never leave the host"
    );
}

/// How many host entries of `kind` the bot's log holds.
fn host_count(w: &mut World, kind: &str) -> usize {
    let page = ok(&read(w, json!({"limit": 200})));
    page["entries"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|e| e["source"] == "host" && e["kind"] == kind)
        .count()
}

#[test]
fn refusals_and_rate_limits_are_noted_once_per_window() {
    let mut w = World::new();
    assert!(w.net.engine.set_rate_limit("member.commands", 3, 60_000));
    let mut limited = 0;
    for _ in 0..20 {
        let resp = w.call(0, "bot.list", json!({}));
        if resp["error"]["code"] == "RATE_LIMITED" {
            limited += 1;
        }
    }
    assert!(limited > 10, "{limited}");
    assert!(w.net.engine.set_rate_limit("member.commands", 1_000, 1_000));
    w.net.advance(60_000);
    assert_eq!(host_count(&mut w, "rate_limited"), 1);
    let note = host_entry(&mut w, "rate_limited").unwrap();
    assert!(note["text"].as_str().unwrap().starts_with("bot.list: "));
    // Forbidden commands, many times: one entry a window.
    let person = w.fx.members[PERSON].member.unwrap();
    for _ in 0..5 {
        err(&w.call(0, "member.kick", json!({"member_id": person})));
    }
    assert_eq!(host_count(&mut w, "refused"), 1);
    w.net.advance(10_000);
    err(&w.call(0, "member.kick", json!({"member_id": person})));
    assert_eq!(host_count(&mut w, "refused"), 2);
}
