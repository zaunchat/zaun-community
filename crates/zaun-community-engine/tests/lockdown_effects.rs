//! What an active lockdown does (specification §8.10, ADR-0016 precedence): the owner is
//! exempt, administrators are bound, forced slowmode, admission controls, newcomers, the
//! stored restrictions, events and expiry.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use crate::lockdown_util;
use crate::support;

use lockdown_util::{audit_actions, grant, set_newcomers};
use serde_json::{Value, json};
use support::{Client, Net, code, community, invite, ok};
use zaun_community_protocol::bits::Permissions as P;

fn enable(net: &mut Net, who: &mut Client, body: Value) -> Value {
    ok(&who.call(net, "moderation.lockdown.enable", None, body))
}

fn invite_create(net: &mut Net, who: &mut Client) -> Value {
    who.call(
        net,
        "invite.create",
        None,
        json!({ "max_uses": 1, "expires_in_s": 600 }),
    )
}

#[test]
fn the_owner_is_exempt_and_administrators_are_bound() {
    let mut net = Net::new();
    let mut f = community(&mut net, "Prec", 2);
    grant(&net, &f.members[0], P::ADMINISTRATOR, 3);
    let body = json!({ "restrictions": [{ "t": "disable_invite_create" }], "expires_in_s": 600 });
    enable(&mut net, &mut f.owner, body);
    let admin = invite_create(&mut net, &mut f.members[0]);
    assert_eq!(code(&admin), "FORBIDDEN");
    assert_eq!(admin["error"]["reason"], "lockdown");
    assert_eq!(
        code(&invite_create(&mut net, &mut f.members[1])),
        "FORBIDDEN"
    );
    ok(&invite_create(&mut net, &mut f.owner));
}

#[test]
fn forced_slowmode_raises_every_channel_but_not_for_the_owner() {
    let mut net = Net::new();
    let mut f = community(&mut net, "Slow", 1);
    let body = json!({ "restrictions": [{ "t": "disable_attachments" }], "expires_in_s": 600, "forced_slowmode_s": 30 });
    assert_eq!(
        enable(&mut net, &mut f.owner, body)["forced_slowmode_s"],
        30
    );
    let g = Some(f.general);
    for who in [&mut f.owner, &mut f.members[0]] {
        ok(&who.call(&mut net, "message.send", g, json!({ "content": "one" })));
    }
    let again = f.members[0].call(&mut net, "message.send", g, json!({ "content": "two" }));
    assert_eq!(code(&again), "SLOWMODE_ACTIVE");
    ok(&f
        .owner
        .call(&mut net, "message.send", g, json!({ "content": "two" })));
}

#[test]
fn admission_controls_and_every_restriction_round_trip() {
    let mut net = Net::new();
    let mut f = community(&mut net, "Adm", 0);
    let secret = invite(&mut net, &mut f.owner);
    let all = [
        "pause_joins",
        "disable_invite_redeem",
        "disable_invite_create",
        "require_approval",
        "restrict_newcomers",
        "disable_attachments",
        "disable_links",
        "disable_mass_mentions",
        "restrict_voice",
        "restrict_expensive",
    ];
    let list: Vec<Value> = all.iter().map(|t| json!({ "t": t })).collect();
    let body = json!({ "restrictions": list, "expires_in_s": 600, "newcomer_window_s": 7200 });
    enable(&mut net, &mut f.owner, body);
    let got = ok(&f
        .owner
        .call(&mut net, "moderation.lockdown.get", None, json!({})));
    assert_eq!(got["lockdown"]["restrictions"], json!(list));
    assert_eq!(got["lockdown"]["newcomer_window_s"], 7200);
    let mut joiner = net.connect("joiner");
    let resp = joiner.redeem(&mut net, f.genesis.community_id, &secret, "j");
    assert_eq!(code(&resp), "ADMISSION_CLOSED");
    let body = json!({ "restrictions": [{ "t": "require_approval" }], "expires_in_s": 600 });
    enable(&mut net, &mut f.owner, body);
    let mut late = net.connect("late");
    let resp = ok(&late.redeem(&mut net, f.genesis.community_id, &secret, "l"));
    assert_eq!(resp["state"], json!({ "t": "pending" }));
}

#[test]
fn restrict_newcomers_binds_only_recent_members() {
    let mut net = Net::new();
    let mut f = community(&mut net, "New", 1);
    set_newcomers(&net, &f.owner, P::CREATE_INVITE);
    let body = json!({ "restrictions": [{ "t": "restrict_newcomers" }], "expires_in_s": 86_400, "newcomer_window_s": 3600 });
    enable(&mut net, &mut f.owner, body);
    let public = ok(&f.members[0].call(&mut net, "moderation.lockdown.get", None, json!({})));
    let affecting = &public["lockdown"]["restrictions_affecting_you"];
    assert_eq!(affecting, &json!([{ "t": "restrict_newcomers" }]));
    let resp = invite_create(&mut net, &mut f.members[0]);
    assert_eq!(resp["error"]["reason"], "lockdown");
    net.advance(3_600_001);
    ok(&invite_create(&mut net, &mut f.members[0]));
}

#[test]
fn events_reach_everyone_and_expiry_ends_the_lockdown() {
    let mut net = Net::new();
    let mut f = community(&mut net, "Ev", 2);
    grant(&net, &f.members[1], P::MANAGE_SAFETY, 1);
    let body = json!({ "restrictions": [{ "t": "disable_links" }], "expires_in_s": 60 });
    let full = enable(&mut net, &mut f.owner, body);
    for m in &mut f.members {
        m.pull(&mut net);
    }
    let kind = "moderation.lockdown.updated";
    let public = &f.members[0].events_of(kind)[0]["body"];
    assert_eq!(public["active"], true);
    assert_eq!(f.members[0].events_of(kind)[0]["actor_id"], Value::Null);
    assert_eq!(
        public["restrictions_affecting_you"],
        json!([{ "t": "disable_links" }])
    );
    assert_eq!(f.members[1].events_of(kind)[0]["body"], full);
    net.advance(61_000);
    let got = ok(&f.members[0].call(&mut net, "moderation.lockdown.get", None, json!({})));
    assert_eq!(got["lockdown"], Value::Null);
    let inactive = json!({ "active": false, "restrictions_affecting_you": [], "expires_at": null });
    for m in &mut f.members {
        m.pull(&mut net);
        assert_eq!(m.events_of(kind).last().unwrap()["body"], inactive);
    }
    assert!(audit_actions(&net, &f.owner).contains(&"lockdown.expire".to_owned()));
    // An expired row never blocks a new lockdown.
    net.advance(1_000);
    let body = json!({ "restrictions": [{ "t": "pause_joins" }], "expires_in_s": 60 });
    enable(&mut net, &mut f.owner, body);
}
