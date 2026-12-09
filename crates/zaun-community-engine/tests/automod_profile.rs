//! AutoMod on names and statuses (specification §8.17): a `member_profile` rule refuses a
//! matching `member.update` (one's own) or `member.status.set`, and at join replaces a
//! matching display name with a neutral one instead of refusing the join.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use crate::admin_common;
use crate::automod_kit;
use crate::membership_kit;
use crate::support;

use admin_common::seed_role;
use automod_kit::{alerts, mod_channel, reason, rule, triggered};
use membership_kit::{open_community, request};
use serde_json::{Value, json};
use support::{Client, Net, code, community, invite, ok};
use zaun_community_protocol::bits::Permissions as P;
use zaun_community_protocol::signed::{AdmissionMode, VerificationLevel};

fn profile_rule(net: &mut Net, owner: &mut Client, words: &[&str], alert: Option<Value>) -> Value {
    let mut actions = vec![json!({"t": "block", "message": "pick another name"})];
    if let Some(ch) = alert {
        actions.push(json!({"t": "alert", "channel_id": ch}));
    }
    rule(
        net,
        owner,
        json!({"name": "names", "trigger": {"t": "member_profile", "keywords": words}, "actions": actions}),
    )
}

fn name_of(net: &mut Net, who: &mut Client, of: &Client) -> String {
    let got = ok(&who.call(net, "member.get", None, json!({"member_id": of.member})));
    got["display_name"].as_str().unwrap().to_owned()
}

#[test]
fn a_matching_name_change_is_refused_and_the_old_name_stays() {
    let mut net = Net::new();
    let mut f = community(&mut net, "Names", 1);
    let c = f.genesis.community_id;
    profile_rule(&mut net, &mut f.owner, &["*admin*"], None);
    let m = &mut f.members[0];
    let me = m.member;
    let resp = m.call(
        &mut net,
        "member.update",
        None,
        json!({"member_id": me, "display_name": "Real Admin"}),
    );
    assert_eq!(code(&resp), "BLOCKED");
    assert_eq!(reason(&resp), "pick another name");
    ok(&m.call(
        &mut net,
        "member.update",
        None,
        json!({"member_id": me, "display_name": "Ada"}),
    ));
    let rows = triggered(&net, c);
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].2["source"], json!([null, "display_name"]));
    assert_eq!(rows[0].2["matched"], json!([null, "Admin"]));
    assert_eq!(rows[0].1, None);
    let mut owner = f.owner;
    assert_eq!(name_of(&mut net, &mut owner, &f.members[0]), "Ada");
    // A message rule never looks at names, and a profile rule never at messages.
    ok(&f.members[0].call(
        &mut net,
        "message.send",
        Some(f.general),
        json!({"content": "admin", "attachments": []}),
    ));
}

#[test]
fn a_moderator_renaming_someone_is_not_checked() {
    let mut net = Net::new();
    let mut f = community(&mut net, "Mods", 2);
    let c = f.genesis.community_id;
    seed_role(&net, c, f.members[0].member, P::MANAGE_NICKNAMES, 2);
    profile_rule(&mut net, &mut f.owner, &["admin"], None);
    let target = f.members[1].member;
    ok(&f.members[0].call(
        &mut net,
        "member.update",
        None,
        json!({"member_id": target, "display_name": "admin"}),
    ));
    assert!(triggered(&net, c).is_empty());
}

#[test]
fn a_matching_status_is_refused_and_alerted() {
    let mut net = Net::new();
    let mut f = community(&mut net, "Status", 1);
    let log = mod_channel(&mut net, &mut f.owner);
    profile_rule(&mut net, &mut f.owner, &["*casino*"], Some(json!(log)));
    let m = &mut f.members[0];
    let resp = m.call(
        &mut net,
        "member.status.set",
        None,
        json!({"text": "best CASINO bonus"}),
    );
    assert_eq!(code(&resp), "BLOCKED");
    ok(&m.call(
        &mut net,
        "member.status.set",
        None,
        json!({"text": "out for lunch"}),
    ));
    // Clearing is never checked.
    ok(&m.call(&mut net, "member.status.set", None, json!({})));
    let got = alerts(&mut net, &mut f.owner);
    assert_eq!(got.len(), 1);
    assert_eq!(got[0]["body"]["source"], "status");
    assert_eq!(got[0]["body"]["matched"], "CASINO");
    assert!(got[0]["body"].get("source_channel_id").is_none());
}

#[test]
fn a_matching_name_at_join_is_replaced_and_alerted_not_refused() {
    let mut net = Net::new();
    let mut f = community(&mut net, "Join", 0);
    let c = f.genesis.community_id;
    let log = mod_channel(&mut net, &mut f.owner);
    profile_rule(&mut net, &mut f.owner, &["moderator"], Some(json!(log)));
    let link = invite(&mut net, &mut f.owner);
    let mut joiner = net.connect("joiner");
    let resp = joiner.redeem(&mut net, c, &link, "Official Moderator");
    ok(&resp);
    let id = joiner.member.unwrap();
    let hex: String = id.as_bytes()[..4]
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    assert_eq!(
        name_of(&mut net, &mut f.owner, &joiner),
        format!("member-{hex}")
    );
    let got = alerts(&mut net, &mut f.owner);
    assert_eq!(got.len(), 1);
    assert_eq!(got[0]["body"]["source"], "join");
    assert_eq!(got[0]["body"]["member_id"], json!(id));
    assert_eq!(got[0]["body"]["matched"], "Moderator");
    let rows = triggered(&net, c);
    assert_eq!(rows[0].0.as_slice(), id.as_bytes());
    // A name that matches nothing is kept.
    let mut other = net.connect("other");
    ok(&other.redeem(&mut net, c, &link, "Grace"));
    assert_eq!(name_of(&mut net, &mut f.owner, &other), "Grace");
}

#[test]
fn an_alert_only_rule_keeps_the_name_at_join() {
    let mut net = Net::new();
    let mut f = community(&mut net, "Watch", 0);
    let c = f.genesis.community_id;
    let log = mod_channel(&mut net, &mut f.owner);
    rule(
        &mut net,
        &mut f.owner,
        json!({"name": "watch", "trigger": {"t": "member_profile", "keywords": ["bot*"]},
            "actions": [{"t": "alert", "channel_id": log}]}),
    );
    let link = invite(&mut net, &mut f.owner);
    let mut joiner = net.connect("joiner");
    ok(&joiner.redeem(&mut net, c, &link, "botty"));
    assert_eq!(name_of(&mut net, &mut f.owner, &joiner), "botty");
    assert_eq!(alerts(&mut net, &mut f.owner).len(), 1);
}

#[test]
fn a_membership_request_is_checked_like_an_invitation() {
    let mut net = Net::new();
    let (mut owner, _) = open_community(&mut net, AdmissionMode::Open, VerificationLevel::None);
    let c = owner.community.unwrap();
    profile_rule(&mut net, &mut owner, &["applicant"], None);
    let mut who = net.connect("asker");
    ok(&request(&mut net, &mut who, c, None));
    assert!(name_of(&mut net, &mut owner, &who).starts_with("member-"));
    assert_eq!(triggered(&net, c).len(), 1);
}
