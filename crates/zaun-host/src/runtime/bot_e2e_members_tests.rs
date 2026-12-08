//! End to end: a hosted bot subscribed to `members` (capability `members`) hears a member
//! join and every change of a member's display name, whoever makes it, through the
//! community's member-event batches (§10.5). The real guest (`echo2`, zaun:bot@0.2.0) logs
//! `member-joined` and `member-updated` with the display name. Building it needs
//! `wasm32-wasip2`, so this runs only with `ZAUN_BOT_GUEST_TESTS=1`.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::time::{Duration, Instant};

use serde_json::json;
use zaun_community_engine::OperatorBotOp;
use zaun_community_engine::clock::{Clock, SystemClock};
use zaun_community_protocol::client::member::{InvitePayload, redeem_body};
use zaun_community_protocol::crypto::SecretKey;
use zaun_community_protocol::ids::Nonce;

use super::bot_e2e_tests::{Host, enabled, guest, package_with};
use crate::transport::TransportEvent;

/// The second member's contact on the fake port.
const FRIEND2: i64 = 6;

/// Member events go at most once per this interval (the engine's `distrib::members::BATCH_MS`,
/// §10.5); [`WITHIN`] adds the time for the bot to log one.
const BATCH_MS: u64 = 3_000;
const WITHIN: Duration = Duration::from_millis(BATCH_MS + 2_000);

#[test]
#[allow(clippy::disallowed_methods, reason = "a test measures real time")]
fn a_hosted_bot_hears_members_join_and_rename() {
    if !enabled() {
        return;
    }
    let component = guest("echo2");
    let mut h = Host::start(false);
    // VIEW_CHANNEL | SEND_MESSAGES; the `members` group of events and its capability.
    let manifest = json!({"app_id": "org.zaun.names", "version": "1.0.0", "name": "Names",
        "permissions": "65537", "capabilities": {"members": true}, "events": ["members"]});
    let card = h.operator(OperatorBotOp::Install {
        package: package_with(&component, "0.2.0", &manifest),
        source: None,
        grants: None,
        role_position: None,
    });
    assert_eq!(card["capabilities"]["members"], true, "{card}");
    let bot = card["bot_id"].as_str().unwrap().to_owned();
    // Live events reach only the members online when they go: the bot's session first.
    h.log_lines(
        &bot,
        &format!("ready {}", card["member_id"].as_str().unwrap()),
        1,
    );

    // A member joins by invitation: the bot hears it with the name it joined under.
    let link = h.owner.call(
        "invite.create",
        None,
        json!({"max_uses": 0, "expires_in_s": null}),
    );
    let invite = InvitePayload::parse(link["link"].as_str().unwrap()).unwrap();
    h.owner
        .events
        .send(TransportEvent::Opened(FRIEND2, true))
        .unwrap();
    let welcome = h.owner.call_as(
        FRIEND2,
        "session.hello",
        None,
        json!({"versions": {"min": 1, "max": 1}, "client_nonce": Nonce::random().unwrap(),
            "capabilities": ["frag"], "community_id": h.community}),
    );
    let challenge = serde_json::from_value(welcome["host_challenge"].clone()).unwrap();
    let key = SecretKey::generate().unwrap();
    let now = SystemClock.now_ms();
    let body = redeem_body(&invite, &key, challenge, "Mallory", now).unwrap();
    let joined = h.owner.call_as(
        FRIEND2,
        "invite.redeem",
        None,
        serde_json::to_value(&body).unwrap(),
    );
    let member = joined["member_id"].as_str().unwrap().to_owned();
    h.log_lines(&bot, &format!("joined {member} Mallory"), 1);

    // The member renames itself; within the next batch the bot hears the new name.
    let at = Instant::now();
    h.owner.call_as(
        FRIEND2,
        "member.update",
        None,
        json!({"member_id": member, "display_name": "Insult"}),
    );
    h.log_lines(&bot, &format!("updated {member} Insult"), 1);
    assert!(at.elapsed() < WITHIN, "{:?}", at.elapsed());

    // A moderator (the owner) renames it back: the bot hears that too.
    let at = Instant::now();
    h.owner.call(
        "member.update",
        None,
        json!({"member_id": member, "display_name": "Renamed"}),
    );
    h.log_lines(&bot, &format!("updated {member} Renamed"), 1);
    assert!(at.elapsed() < WITHIN, "{:?}", at.elapsed());

    // A custom status is a `member.updated` too. zaun:bot's `member` carries no status, so
    // the bot sees the same name once more.
    h.owner.call_as(
        FRIEND2,
        "member.status.set",
        None,
        json!({"text": "Out for lunch"}),
    );
    h.log_lines(&bot, &format!("updated {member} Renamed"), 2);
    h.stop();
}
