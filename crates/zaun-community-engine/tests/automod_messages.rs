//! AutoMod on messages (specification §8.17): each trigger, each action, edits, evasion,
//! exemptions, idempotency, and compiled rules that follow every change.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use crate::admin_common;
use crate::automod_kit;
use crate::support;

use admin_common::{channel, seed_role};
use automod_kit::{alerts, history, keyword_rule, mod_channel, post, reason, rule, triggered};
use serde_json::json;
use support::{Net, code, community, ok};
use zaun_community_protocol::bits::Permissions as P;
use zaun_community_protocol::ids::RequestId;

#[test]
fn a_blocked_post_is_refused_kept_from_everyone_alerted_and_audited() {
    let mut net = Net::new();
    let mut f = community(&mut net, "Block", 2);
    let c = f.genesis.community_id;
    let log = mod_channel(&mut net, &mut f.owner);
    let made = keyword_rule(
        &mut net,
        &mut f.owner,
        &["free nitro"],
        "No scams here.",
        Some(log),
    );
    let ch = f.general;
    let text = "get FREE NITRO at my site";
    let resp = post(&mut net, &mut f.members[0], ch, text);
    assert_eq!(code(&resp), "BLOCKED");
    assert_eq!(reason(&resp), "No scams here.");
    assert!(history(&mut net, &mut f.members[1], ch).is_empty());
    f.members[1].pull(&mut net);
    assert!(f.members[1].events_of("message.created").is_empty());
    // The alert, in the rule's channel, posted by the host.
    let got = alerts(&mut net, &mut f.owner);
    assert_eq!(got.len(), 1);
    let alert = &got[0];
    assert_eq!(alert["stream"], "channel");
    assert_eq!(alert["channel_id"], json!(log));
    assert_eq!(alert["actor_id"], json!(null));
    let body = &alert["body"];
    assert_eq!(body["rule_id"], made["rule_id"]);
    assert_eq!(body["rule_name"], "words");
    assert_eq!(body["trigger"], "keyword");
    assert_eq!(body["member_id"], json!(f.members[0].member.unwrap()));
    assert_eq!(body["source"], "message");
    assert_eq!(body["source_channel_id"], json!(ch));
    assert_eq!(body["matched"], "FREE NITRO");
    assert_eq!(body["actions"], json!(["block", "alert"]));
    assert!(body.get("message_id").is_none(), "a blocked post has no id");
    // Members who cannot see the log channel hear nothing.
    assert!(alerts(&mut net, &mut f.members[1]).is_empty());
    // Audited: the member, the channel, the rule and what matched; never the message.
    let rows = triggered(&net, c);
    assert_eq!(rows.len(), 1);
    let (actor, at, changes) = &rows[0];
    assert_eq!(actor.as_slice(), f.members[0].member.unwrap().as_bytes());
    assert_eq!(at.as_deref(), Some(ch.as_bytes().as_slice()));
    assert_eq!(changes["matched"], json!([null, "FREE NITRO"]));
    assert_eq!(changes["rule"], json!([null, "words"]));
    assert_eq!(changes["actions"], json!([null, ["block", "alert"]]));
    assert!(!changes.to_string().contains("my site"));
}

#[test]
fn a_resend_of_a_blocked_post_gets_the_same_answer_and_acts_once() {
    let mut net = Net::new();
    let mut f = community(&mut net, "Resend", 1);
    let c = f.genesis.community_id;
    keyword_rule(&mut net, &mut f.owner, &["spam"], "no", None);
    let ch = f.general;
    let rid = RequestId::random().unwrap();
    let body = json!({"content": "spam spam", "attachments": []});
    let m = &mut f.members[0];
    let first = m.call_with(&mut net, "message.send", rid, m.community, Some(ch), &body);
    // Past the quiet window a resend is answered again, from the idempotency record.
    net.advance(31_000);
    let again = m.call_with(&mut net, "message.send", rid, m.community, Some(ch), &body);
    assert_eq!(code(&first), "BLOCKED");
    assert_eq!(first["error"], again["error"]);
    assert_eq!(triggered(&net, c).len(), 1);
}

#[test]
fn an_edit_is_checked_and_a_blocked_one_leaves_the_message() {
    let mut net = Net::new();
    let mut f = community(&mut net, "Edit", 1);
    let c = f.genesis.community_id;
    let ch = f.general;
    let sent = ok(&post(&mut net, &mut f.members[0], ch, "hello there"));
    keyword_rule(&mut net, &mut f.owner, &["*crypto*"], "no coins", None);
    let edit = json!({"message_id": sent["message_id"], "content": "buy cryptocoins"});
    let resp = f.members[0].call(&mut net, "message.edit", Some(ch), edit);
    assert_eq!(reason(&resp), "no coins");
    assert_eq!(history(&mut net, &mut f.owner, ch), ["hello there"]);
    let rows = triggered(&net, c);
    assert_eq!(rows[0].2["source"], json!([null, "edit"]));
    assert_eq!(rows[0].2["matched"], json!([null, "cryptocoins"]));
    let fine = json!({"message_id": sent["message_id"], "content": "hello again"});
    ok(&f.members[0].call(&mut net, "message.edit", Some(ch), fine));
}

#[test]
fn lookalike_letters_and_invisible_characters_do_not_evade() {
    let mut net = Net::new();
    let mut f = community(&mut net, "Evasion", 1);
    keyword_rule(&mut net, &mut f.owner, &["paypal"], "no", None);
    let ch = f.general;
    // Cyrillic р/а/у, a fullwidth L, a zero-width space and an accent.
    for evasive in ["раураl", "pay\u{200B}pal", "PAYPAＬ", "páypal"] {
        let resp = post(
            &mut net,
            &mut f.members[0],
            ch,
            &format!("log in to {evasive} now"),
        );
        assert_eq!(code(&resp), "BLOCKED", "{evasive}");
    }
    ok(&post(
        &mut net,
        &mut f.members[0],
        ch,
        "paypalish is another word",
    ));
}

#[test]
fn the_owner_administrators_managers_bots_and_exempt_roles_and_channels_are_not_checked() {
    let mut net = Net::new();
    let mut f = community(&mut net, "Exempt", 5);
    let c = f.genesis.community_id;
    support::mark_external_bot(&net, c, f.members[4].member.unwrap());
    let cat = channel(
        &mut net,
        &mut f.owner,
        json!({"kind": {"t": "category"}, "name": "off-topic"}),
    );
    let child = channel(
        &mut net,
        &mut f.owner,
        json!({"kind": {"t": "text"}, "name": "memes", "parent_id": cat}),
    );
    let quiet = channel(
        &mut net,
        &mut f.owner,
        json!({"kind": {"t": "text"}, "name": "quiet"}),
    );
    let trusted = seed_role(&net, c, f.members[2].member, P::empty(), 1);
    rule(
        &mut net,
        &mut f.owner,
        json!({"name": "r", "trigger": {"t": "keyword", "keywords": ["darn"]},
            "actions": [{"t": "block"}], "exempt_roles": [trusted], "exempt_channels": [cat]}),
    );
    seed_role(&net, c, f.members[0].member, P::ADMINISTRATOR, 2);
    seed_role(&net, c, f.members[1].member, P::MANAGE_COMMUNITY, 3);
    let ch = f.general;
    ok(&post(&mut net, &mut f.owner, ch, "darn"));
    ok(&post(&mut net, &mut f.members[0], ch, "darn"));
    ok(&post(&mut net, &mut f.members[1], ch, "darn"));
    ok(&post(&mut net, &mut f.members[2], ch, "darn"));
    // A bot member.
    ok(&post(&mut net, &mut f.members[4], ch, "darn"));
    // A channel of an exempt category is exempt; another channel is not.
    ok(&post(&mut net, &mut f.members[3], child, "darn"));
    assert_eq!(
        code(&post(&mut net, &mut f.members[3], quiet, "darn")),
        "BLOCKED"
    );
    assert_eq!(
        code(&post(&mut net, &mut f.members[3], ch, "darn")),
        "BLOCKED"
    );
    // The default refusal text.
    let resp = post(&mut net, &mut f.members[3], ch, "darn");
    assert_eq!(reason(&resp), "blocked by this community's AutoMod");
    assert_eq!(triggered(&net, c).len(), 3);
}

#[test]
fn an_alert_only_rule_lets_the_post_through_and_names_it() {
    let mut net = Net::new();
    let mut f = community(&mut net, "Alert", 1);
    let log = mod_channel(&mut net, &mut f.owner);
    rule(
        &mut net,
        &mut f.owner,
        json!({"name": "watch", "trigger": {"t": "keyword", "keywords": ["refund*"]},
            "actions": [{"t": "alert", "channel_id": log}]}),
    );
    let sent = ok(&post(
        &mut net,
        &mut f.members[0],
        f.general,
        "I want refunds",
    ));
    let got = alerts(&mut net, &mut f.owner);
    assert_eq!(got.len(), 1);
    assert_eq!(got[0]["body"]["message_id"], sent["message_id"]);
    assert_eq!(got[0]["body"]["matched"], "refunds");
    assert_eq!(
        history(&mut net, &mut f.owner, f.general),
        ["I want refunds"]
    );
}

#[test]
fn a_timeout_action_times_the_member_out() {
    let mut net = Net::new();
    let mut f = community(&mut net, "Timeout", 2);
    let c = f.genesis.community_id;
    seed_role(&net, c, f.members[1].member, P::TIMEOUT_MEMBERS, 1);
    rule(
        &mut net,
        &mut f.owner,
        json!({"name": "t", "trigger": {"t": "keyword", "keywords": ["raid"]},
            "actions": [{"t": "block"}, {"t": "timeout", "duration_s": 600}]}),
    );
    let ch = f.general;
    let now = net.clock_now();
    assert_eq!(
        code(&post(&mut net, &mut f.members[0], ch, "raid now")),
        "BLOCKED"
    );
    let until = now + 600_000;
    for who in &mut f.members {
        who.pull(&mut net);
        let heard = who.events_of("member.timed_out");
        assert_eq!(heard.len(), 1);
        assert_eq!(heard[0]["body"]["until"], json!(until));
    }
    // Timed out: even a harmless post is refused now.
    assert_eq!(
        code(&post(&mut net, &mut f.members[0], ch, "hello")),
        "TIMED_OUT"
    );
    let rows = triggered(&net, c);
    assert_eq!(rows[0].2["actions"], json!([null, ["block", "timeout"]]));
}

#[test]
fn mention_spam_counts_unique_mentions() {
    let mut net = Net::new();
    let mut f = community(&mut net, "Mentions", 4);
    rule(
        &mut net,
        &mut f.owner,
        json!({"name": "m", "trigger": {"t": "mention_spam", "max_mentions": 2}, "actions": [{"t": "block"}]}),
    );
    let ids: Vec<_> = f.members.iter().map(|m| m.member.unwrap()).collect();
    let ch = f.general;
    let send = |net: &mut Net, f: &mut support::Fixture, n: usize| {
        let body = json!({"content": "hi", "attachments": [], "mentions": {"everyone": false, "members": ids[1..=n], "roles": []}});
        f.members[0].call(net, "message.send", Some(ch), body)
    };
    ok(&send(&mut net, &mut f, 2));
    let resp = send(&mut net, &mut f, 3);
    assert_eq!(code(&resp), "BLOCKED");
}

#[test]
fn links_rules_block_every_link_or_listed_domains() {
    let mut net = Net::new();
    let mut f = community(&mut net, "Links", 1);
    rule(
        &mut net,
        &mut f.owner,
        json!({"name": "l", "trigger": {"t": "links", "domains": ["evil.example"]}, "actions": [{"t": "block"}]}),
    );
    let ch = f.general;
    let m = &mut f.members[0];
    assert_eq!(
        code(&post(&mut net, m, ch, "see https://cdn.evil.example/x")),
        "BLOCKED"
    );
    ok(&post(&mut net, m, ch, "see https://good.example/x"));
    let all = rule(
        &mut net,
        &mut f.owner,
        json!({"name": "all", "trigger": {"t": "links", "allow": ["zaun.chat"]}, "actions": [{"t": "block"}]}),
    );
    let m = &mut f.members[0];
    assert_eq!(
        code(&post(&mut net, m, ch, "see www.good.example")),
        "BLOCKED"
    );
    ok(&post(&mut net, m, ch, "docs at https://zaun.chat/docs"));
    ok(&post(&mut net, m, ch, "no links here"));
    ok(&f.owner.call(
        &mut net,
        "automod.rules.delete",
        None,
        json!({"rule_id": all["rule_id"]}),
    ));
}

#[test]
fn every_rule_change_applies_to_the_next_message() {
    let mut net = Net::new();
    let mut f = community(&mut net, "Cache", 1);
    let made = keyword_rule(&mut net, &mut f.owner, &["alpha"], "no", None);
    let id = made["rule_id"].clone();
    let ch = f.general;
    assert_eq!(
        code(&post(&mut net, &mut f.members[0], ch, "alpha")),
        "BLOCKED"
    );
    let update = |net: &mut Net, f: &mut support::Fixture, body| {
        ok(&f.owner.call(net, "automod.rules.update", None, body));
    };
    update(
        &mut net,
        &mut f,
        json!({"rule_id": id, "trigger": {"t": "keyword", "keywords": ["beta"]}}),
    );
    ok(&post(&mut net, &mut f.members[0], ch, "alpha"));
    assert_eq!(
        code(&post(&mut net, &mut f.members[0], ch, "beta")),
        "BLOCKED"
    );
    update(&mut net, &mut f, json!({"rule_id": id, "enabled": false}));
    ok(&post(&mut net, &mut f.members[0], ch, "beta"));
    update(&mut net, &mut f, json!({"rule_id": id, "enabled": true}));
    assert_eq!(
        code(&post(&mut net, &mut f.members[0], ch, "beta")),
        "BLOCKED"
    );
    // A refused update changes nothing, cached or stored.
    let bad = json!({"rule_id": id, "trigger": {"t": "keyword", "keywords": ["gamma"], "regex": ["(?=x)"]}});
    assert_eq!(
        code(&f.owner.call(&mut net, "automod.rules.update", None, bad)),
        "BAD_REQUEST"
    );
    ok(&post(&mut net, &mut f.members[0], ch, "gamma"));
    ok(&f.owner.call(
        &mut net,
        "automod.rules.delete",
        None,
        json!({"rule_id": id}),
    ));
    ok(&post(&mut net, &mut f.members[0], ch, "beta"));
}
