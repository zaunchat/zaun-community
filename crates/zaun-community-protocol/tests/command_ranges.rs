//! Numeric ranges and page sizes (specification §8, §12): at the bound accepted, past it
//! BAD_REQUEST naming the field.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use serde_json::{Value, json};
use zaun_community_protocol::command::{BodyError, Command};

const A: &str = "Kc9vQ1uN2mR8sT0pW4yZ6A";
const B: &str = "q8c2mD3nXyQe7pLs1aB0vw";

fn parse(name: &str, body: &Value) -> Result<Command, BodyError> {
    Command::parse(name, &body.to_string())
}

fn ok(name: &str, body: Value) {
    if let Err(e) = parse(name, &body) {
        panic!("{name} {body}: {e:?}");
    }
}

fn too_large(name: &str, body: Value, field: &str, limit: u64) {
    let want = BodyError::PayloadTooLarge {
        field: field.into(),
        limit,
    };
    assert_eq!(parse(name, &body).err(), Some(want), "{name} {body}");
}

fn bad(name: &str, body: Value, field: &str) {
    match parse(name, &body) {
        Err(BodyError::BadRequest { field: Some(f), .. }) if f == field => {}
        other => panic!("{name} {body}: expected BAD_REQUEST({field}), got {other:?}"),
    }
}

#[test]
fn page_limits() {
    for (name, max, extra) in [
        ("member.list", 200, json!({})),
        ("member.bans", 100, json!({})),
        ("message.history", 100, json!({})),
        ("invite.list", 100, json!({})),
        ("invite.uses", 100, json!({"invite_id": A})),
        ("audit.list", 100, json!({})),
        ("membership.pending", 100, json!({})),
        ("report.list", 100, json!({})),
        ("community.rotations", 4, json!({})),
        ("sync.events", 200, json!({"stream": "member", "after": 0})),
        ("sync.snapshot", 100, json!({"part": "roles"})),
        (
            "reaction.list",
            100,
            json!({"message_id": A, "emoji": "👍"}),
        ),
    ] {
        let with = |limit: u32| {
            let mut body = extra.clone();
            body["limit"] = json!(limit);
            body
        };
        ok(name, with(max));
        bad(name, with(max + 1), "limit");
        bad(name, with(0), "limit");
    }
}

#[test]
fn numeric_ranges() {
    let invite = |uses: u32, exp: Value| json!({"max_uses": uses, "expires_in_s": exp});
    ok("invite.create", invite(100_000, json!(2_592_000)));
    ok("invite.create", invite(0, Value::Null));
    bad("invite.create", invite(100_001, Value::Null), "max_uses");
    bad("invite.create", invite(1, json!(2_592_001)), "expires_in_s");
    bad("invite.create", invite(1, json!(0)), "expires_in_s");
    let slow = |s: u32| json!({"channel_id": A, "slowmode_s": s});
    ok("channel.update", slow(21_600));
    bad("channel.update", slow(21_601), "slowmode_s");
    let last_n = |n: u32| json!({"channel_id": A, "history": {"t": "last_n", "c": n}});
    ok("channel.update", last_n(10_000));
    ok("channel.update", last_n(1));
    bad("channel.update", last_n(10_001), "history");
    bad("channel.update", last_n(0), "history");
    let ban = |s: u64| json!({"member_id": A, "delete_messages_s": s});
    ok("member.ban", ban(604_800));
    bad("member.ban", ban(604_801), "delete_messages_s");
    ok("role.create", json!({"name": "r", "color": 0x00FF_FFFF}));
    bad(
        "role.create",
        json!({"name": "r", "color": 0x0100_0000}),
        "color",
    );
    let lock = |exp: u64, slow: u32| json!({"restrictions": [{"t": "pause_joins"}], "expires_in_s": exp, "forced_slowmode_s": slow});
    ok("moderation.lockdown.enable", lock(60, 21_600));
    ok("moderation.lockdown.enable", lock(604_800, 0));
    bad("moderation.lockdown.enable", lock(59, 0), "expires_in_s");
    bad(
        "moderation.lockdown.enable",
        lock(604_801, 0),
        "expires_in_s",
    );
    bad(
        "moderation.lockdown.enable",
        lock(60, 21_601),
        "forced_slowmode_s",
    );
    let window = |w: u64| json!({"restrictions": [{"t": "restrict_newcomers"}], "expires_in_s": 60, "newcomer_window_s": w});
    ok("moderation.lockdown.enable", window(2_592_000));
    bad(
        "moderation.lockdown.enable",
        window(2_592_001),
        "newcomer_window_s",
    );
    let expiry = |s: u64| json!({"pending_expiry_s": s});
    ok("admission.policy.update", expiry(2_592_000));
    bad(
        "admission.policy.update",
        expiry(2_592_001),
        "pending_expiry_s",
    );
    bad(
        "message.history",
        json!({"limit": 1, "after": 9_007_199_254_740_992_u64}),
        "after",
    );
}

#[test]
fn emoji() {
    let add = |e: &str| json!({"message_id": A, "emoji": e});
    for good in ["👍", "1️⃣", "👩🏽‍💻", "🇸🇪"] {
        ok("reaction.add", add(good));
    }
    let long = "👍".repeat(16);
    ok("reaction.add", add(&long));
    too_large("reaction.add", add(&format!("{long}x")), "emoji", 64);
    for not_emoji in ["", "ok", "👍 ", "a\u{0}"] {
        bad("reaction.add", add(not_emoji), "emoji");
    }
    ok(
        "reaction.remove",
        json!({"message_id": A, "emoji": "👍", "member_id": B}),
    );
}

#[test]
fn clock_relative_bounds() {
    const NOW: u64 = 1_795_551_600_000;
    const DAY: u64 = 86_400_000;
    let timeout = |until: u64| {
        Command::parse(
            "member.timeout",
            &json!({"member_id": A, "until": until}).to_string(),
        )
        .unwrap()
    };
    timeout(NOW + 28 * DAY).validate_at(NOW).unwrap();
    assert!(
        matches!(timeout(NOW + 28 * DAY + 1).validate_at(NOW), Err(BodyError::BadRequest { field: Some(f), .. }) if f == "until")
    );
    let suspend = |until: u64| {
        Command::parse(
            "membership.suspend",
            &json!({"member_id": A, "until": until}).to_string(),
        )
        .unwrap()
    };
    suspend(NOW + 90 * DAY).validate_at(NOW).unwrap();
    assert!(suspend(NOW + 90 * DAY + 1).validate_at(NOW).is_err());
    let cleared = Command::parse(
        "member.timeout",
        &json!({"member_id": A, "until": null}).to_string(),
    )
    .unwrap();
    cleared.validate_at(NOW).unwrap();
}

#[test]
fn bot_1_1_filters() {
    // member.list: a display-name prefix of 1–32 scalars; any role but @everyone.
    ok("member.list", json!({"limit": 1, "query": "é".repeat(32)}));
    ok(
        "member.list",
        json!({"limit": 1, "query": "a", "role_id": B}),
    );
    too_large(
        "member.list",
        json!({"limit": 1, "query": "a".repeat(33)}),
        "query",
        32,
    );
    bad("member.list", json!({"limit": 1, "query": ""}), "query");
    bad(
        "member.list",
        json!({"limit": 1, "role_id": "AAAAAAAAAAAAAAAAAAAAAA"}),
        "role_id",
    );
    // audit.list: a target id of at most 64 bytes.
    ok(
        "audit.list",
        json!({"limit": 1, "target_id": "a".repeat(64)}),
    );
    too_large(
        "audit.list",
        json!({"limit": 1, "target_id": "a".repeat(65)}),
        "target_id",
        64,
    );
    bad(
        "audit.list",
        json!({"limit": 1, "target_id": ""}),
        "target_id",
    );
    // reaction.clear: the emoji, when given, is checked as reaction.add's.
    ok("reaction.clear", json!({"message_id": A}));
    bad(
        "reaction.clear",
        json!({"message_id": A, "emoji": "x"}),
        "emoji",
    );
    bad(
        "reaction.list",
        json!({"message_id": A, "emoji": "x"}),
        "emoji",
    );
}
