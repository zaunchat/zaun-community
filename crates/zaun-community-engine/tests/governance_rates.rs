//! F6 (specification §12): moderation has a budget no community aggregate can drain, holders
//! of a moderation bit are not starved by a raid draining the community's history, sync,
//! messages or profile aggregates, and probation members share a quarter of each.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use crate::lockdown_util;
use crate::membership_kit;
use crate::support;

use lockdown_util::grant;
use membership_kit::{open_community, request};
use serde_json::{Value, json};
use support::{Client, Net, code, community, ok};
use zaun_community_protocol::bits::Permissions as P;
use zaun_community_protocol::ids::ChannelId;
use zaun_community_protocol::signed::{AdmissionMode as Mode, VerificationLevel as Level};

fn limited(r: &Value, scope: &str, category: &str) {
    assert_eq!(code(r), "RATE_LIMITED", "{r}");
    assert_eq!(r["error"]["scope"], scope, "{r}");
    assert_eq!(r["error"]["category"], category, "{r}");
}

fn history(net: &mut Net, who: &mut Client, ch: ChannelId) -> Value {
    who.call(net, "message.history", Some(ch), json!({ "limit": 10 }))
}

#[test]
fn moderation_commands_have_their_own_member_budget() {
    let mut net = Net::new();
    net.flat_standing();
    let mut f = community(&mut net, "ModBudget", 0);
    for _ in 0..60 {
        ok(&f
            .owner
            .call(&mut net, "report.list", None, json!({ "limit": 1 })));
    }
    let r = f
        .owner
        .call(&mut net, "report.list", None, json!({ "limit": 1 }));
    limited(&r, "member", "moderation");
}

#[test]
fn deleting_another_members_message_is_moderation_not_messages() {
    let mut net = Net::new();
    net.flat_standing();
    let mut f = community(&mut net, "ModDelete", 1);
    let g = Some(f.general);
    let theirs = ok(&f.members[0].call(&mut net, "message.send", g, json!({ "content": "x" })));
    net.engine.set_rate_limit("member.messages", 2, 60_000);
    let mine = ok(&f
        .owner
        .call(&mut net, "message.send", g, json!({ "content": "a" })));
    ok(&f
        .owner
        .call(&mut net, "message.send", g, json!({ "content": "b" })));
    let other = json!({ "message_id": theirs["message_id"] });
    ok(&f.owner.call(&mut net, "message.delete", g, other));
    let own = json!({ "message_id": mine["message_id"] });
    limited(
        &f.owner.call(&mut net, "message.delete", g, own),
        "member",
        "messages",
    );
}

#[test]
fn a_drained_community_aggregate_does_not_starve_moderators() {
    let mut net = Net::new();
    let mut f = community(&mut net, "Raid", 3);
    let g = f.general;
    grant(&net, &f.members[2], P::KICK_MEMBERS, 1);
    net.engine.set_rate_limit("community.history", 2, 60_000);
    ok(&history(&mut net, &mut f.members[0], g));
    ok(&history(&mut net, &mut f.members[1], g));
    limited(
        &history(&mut net, &mut f.members[0], g),
        "community",
        "history",
    );
    // A moderator and the owner keep their member and host budgets only.
    ok(&history(&mut net, &mut f.members[2], g));
    ok(&history(&mut net, &mut f.owner, g));
}

#[test]
fn probation_members_share_a_quarter_of_the_community_aggregate() {
    let mut net = Net::new();
    let (mut owner, general) = open_community(&mut net, Mode::Open, Level::Low);
    let c = owner.community.unwrap();
    let g: ChannelId = serde_json::from_value(general).unwrap();
    let mut newcomers = Vec::new();
    for i in 0..3 {
        let mut a = net.connect(&format!("p{i}"));
        ok(&request(&mut net, &mut a, c, None));
        newcomers.push(a);
    }
    // The third ends probation early: it draws from the community aggregate.
    let body = json!({ "member_id": newcomers[2].member });
    ok(&owner.call(&mut net, "membership.approve", None, body));
    net.engine.set_rate_limit("community.history", 8, 60_000);
    ok(&history(&mut net, &mut newcomers[0], g));
    ok(&history(&mut net, &mut newcomers[1], g));
    let r = history(&mut net, &mut newcomers[0], g);
    limited(&r, "community", "history");
    for _ in 0..3 {
        ok(&history(&mut net, &mut newcomers[2], g));
    }
}

#[test]
fn renaming_another_member_costs_moderation() {
    let mut net = Net::new();
    net.flat_standing();
    let mut f = community(&mut net, "Rename", 1);
    net.engine.set_rate_limit("member.moderation", 2, 60_000);
    let me = f.members[0].member;
    for i in 0..2 {
        let b = json!({ "member_id": me, "display_name": format!("n{i}") });
        ok(&f.owner.call(&mut net, "member.update", None, b));
    }
    let b = json!({ "member_id": me, "display_name": "n2" });
    let r = f.owner.call(&mut net, "member.update", None, b);
    limited(&r, "member", "moderation");
    // One's own name stays a `profile` change.
    let own = json!({ "member_id": f.owner.member, "display_name": "me" });
    ok(&f.owner.call(&mut net, "member.update", None, own));
}
