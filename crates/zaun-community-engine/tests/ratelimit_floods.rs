//! Floods are bounded (specification §12 "Rate limits"): a raid of joins (alert, new members
//! slowed), guessing invitations, a churn of new connections, upload bytes, and load shedding
//! that keeps messages and moderation going. The welcome reports the budgets; the operator's
//! log line counts refusals without content.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use crate::abuse_kit::{audited, limited, post, reason, safety_alerts};
use crate::support::{Net, code, community, invite, ok, registration};
use serde_json::json;
use zaun_community_engine::transport::Control;
use zaun_community_engine::{AttachmentLimits, CreationPolicy, EngineConfig};
use zaun_community_protocol::crypto::content_hash;
use zaun_community_protocol::ids::RequestId;
use zaun_community_protocol::signed::Purpose;

#[test]
fn a_raid_of_joins_alerts_moderators_and_slows_the_raiders() {
    let mut net = Net::new();
    for rule in [
        "community.invite_redeem",
        "invite.invite_redeem",
        "host.invite_redeem",
    ] {
        net.engine.set_rate_limit(rule, 1_000, 60_000);
    }
    let mut f = community(&mut net, "Raid", 0);
    let link = invite(&mut net, &mut f.owner);
    let c = f.genesis.community_id;
    let mut raiders = Vec::new();
    for i in 0..40 {
        let mut m = net.connect(&format!("raider{i}"));
        ok(&m.redeem(&mut net, c, &link, "raider"));
        raiders.push(m);
    }
    net.advance(1_000);
    assert_eq!(
        audited(&net, "ratelimit.raid"),
        1,
        "{:?}",
        net.engine.take_diagnostics()
    );
    let alerts = safety_alerts(&mut net, &mut f.owner);
    assert_eq!(alerts.len(), 1, "{alerts:?}");
    assert_eq!(alerts[0]["body"]["kind"], "raid");
    assert_eq!(alerts[0]["body"]["suggestion"], "lockdown");
    assert_eq!(audited(&net, "ratelimit.raid"), 1);
    // A raider gets a quarter of the member budget (120 → 30); the owner is untouched.
    let raider = &mut raiders[0];
    let sent = (0..40)
        .take_while(|i| {
            !limited(&post(
                &mut net,
                raider,
                f.general,
                &format!("hi {i} {}", "!".repeat(*i)),
            ))
        })
        .count();
    assert_eq!(sent, 30);
    for i in 0..40 {
        ok(&post(
            &mut net,
            &mut f.owner,
            f.general,
            &format!("calm down {i}"),
        ));
    }
}

#[test]
fn guessing_invitations_slows_to_two_guesses_a_minute_then_cools_down() {
    let mut net = Net::new();
    let f = community(&mut net, "Guess", 0);
    let c = f.genesis.community_id;
    let mut g = net.connect("guesser");
    g.hello(&mut net, Some(c));
    let guess = |net: &mut Net, g: &mut crate::support::Client, n: u8| {
        let secret = zaun_community_protocol::b64::encode(&[n; 32]);
        let reg = registration(
            &g.key,
            Purpose::JoinByInvitation,
            c,
            g.host_id.unwrap(),
            g.challenge.unwrap(),
            net.clock_now(),
        );
        let body = json!({ "invite_secret": secret, "member_public_key": g.key.public_key(),
            "registration": reg, "profile": { "display_name": "g" } });
        g.call_with(
            net,
            "invite.redeem",
            RequestId::random().unwrap(),
            Some(c),
            None,
            &body,
        )
    };
    let first: Vec<String> = (0..3).map(|n| code(&guess(&mut net, &mut g, n))).collect();
    assert_eq!(
        first.iter().filter(|c| *c == "RATE_LIMITED").count(),
        1,
        "{first:?}"
    );
    let mut cooled = false;
    for n in 0..200 {
        net.advance(1_500);
        let r = guess(&mut net, &mut g, n);
        cooled |= reason(&r).as_deref() == Some("cooldown");
    }
    assert!(cooled);
}

#[test]
fn a_churn_of_new_connections_is_closed_before_anything_is_stored() {
    let mut net = Net::new();
    net.engine.set_rate_limit("host.connections", 5, 1_000);
    for i in 0..10 {
        net.connect(&format!("churn{i}"));
    }
    let closed = |net: &Net| {
        net.transport
            .controls
            .iter()
            .filter(|c| matches!(c, Control::Close(_)))
            .count()
    };
    assert_eq!(closed(&net), 5);
    net.advance(1_000);
    let mut late = net.connect("late");
    assert_eq!(closed(&net), 5);
    assert!(late.hello(&mut net, None)["host_challenge"].is_string());
}

#[test]
fn upload_bytes_have_an_hourly_budget() {
    let mut net = Net::with_config(EngineConfig {
        creation: CreationPolicy::Open,
        attachments: Some(AttachmentLimits::default()),
        ..EngineConfig::default()
    });
    net.engine
        .set_rate_limit("member_bytes.attachments", 60, 3_600_000);
    let mut f = community(&mut net, "Bytes", 1);
    let upload = |net: &mut Net, f: &mut crate::support::Fixture, i: u8| {
        let hash = zaun_community_protocol::b64::encode(&content_hash(&[i]));
        let body = json!({"name": "a.bin", "size": 24 * 1024 * 1024, "mime": "video/mp4",
            "sha3_256": hash, "keep": true});
        f.members[0].call(net, "attachment.upload", Some(f.general), body)
    };
    // A new member: half of 60 MiB, so one 24 MiB file, then wait.
    assert!(!limited(&upload(&mut net, &mut f, 1)));
    let r = upload(&mut net, &mut f, 2);
    assert!(limited(&r), "{r}");
    assert_eq!(
        (r["error"]["scope"].clone(), r["error"]["category"].clone()),
        (json!("member"), json!("attachments"))
    );
}

#[test]
fn under_load_bulk_reads_wait_but_messages_and_moderators_go_on() {
    let mut net = Net::new();
    let mut f = community(&mut net, "Load", 1);
    net.engine.set_backlog(900);
    let history = json!({ "limit": 50 });
    let r = f.members[0].call(
        &mut net,
        "message.history",
        Some(f.general),
        history.clone(),
    );
    assert!(limited(&r), "{r}");
    assert_eq!(reason(&r).as_deref(), Some("overload"));
    assert_eq!(r["error"]["scope"], "host");
    ok(&post(&mut net, &mut f.members[0], f.general, "still here"));
    ok(&f.owner.call(
        &mut net,
        "message.history",
        Some(f.general),
        history.clone(),
    ));
    net.advance(2_000);
    ok(&f.members[0].call(&mut net, "message.history", Some(f.general), history));
}

#[test]
fn the_welcome_reports_the_budgets_and_the_members_share() {
    let mut net = Net::new();
    let mut f = community(&mut net, "Hints", 1);
    let c = Some(f.genesis.community_id);
    let mine = f.members[0].hello(&mut net, c);
    assert_eq!(mine["limits"]["rate"]["messages"], json!([120, 60_000]));
    assert_eq!(mine["limits"]["rate"]["scale_pct"], 50);
    let owners = f.owner.hello(&mut net, c);
    assert_eq!(owners["limits"]["rate"]["scale_pct"], 400);
    net.engine.set_rate_limit("member.messages", 30, 60_000);
    let again = f.members[0].hello(&mut net, c);
    assert_eq!(again["limits"]["rate"]["messages"], json!([30, 60_000]));
}

#[test]
fn the_operator_log_counts_refusals_by_rule_without_content() {
    let mut net = Net::new();
    let mut f = community(&mut net, "Log", 1);
    net.engine.set_rate_limit("member.messages", 1, 60_000);
    ok(&post(
        &mut net,
        &mut f.members[0],
        f.general,
        "secret words",
    ));
    assert!(limited(&post(
        &mut net,
        &mut f.members[0],
        f.general,
        "more secret words"
    )));
    net.advance(61_000);
    let line = net.engine.take_rate_report().unwrap();
    assert!(line.contains("member.messages 1"), "{line}");
    assert!(!line.contains("secret"), "{line}");
}
