//! AutoMod rules (specification §8.17): `automod.rules.*` need `MANAGE_COMMUNITY`, are
//! audited and told to managers; at most 10; a regex, keyword, role or channel that does not
//! hold is refused at save; a trigger keeps its kind.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use crate::admin_common;
use crate::automod_kit;
use crate::support;

use admin_common::{audit_actions, channel, raw, seed_role};
use automod_kit::{keyword_rule, mod_channel};
use serde_json::{Value, json};
use support::{Net, code, community, ok};
use zaun_community_protocol::bits::Permissions as P;
use zaun_community_protocol::limits::AUTOMOD_RULES_MAX;

fn create_body(trigger: Value) -> Value {
    json!({"name": "r", "trigger": trigger, "actions": [{"t": "block"}]})
}

#[test]
fn managing_rules_needs_manage_community() {
    let mut net = Net::new();
    let mut f = community(&mut net, "Perms", 2);
    let c = f.genesis.community_id;
    let body = create_body(json!({"t": "keyword", "keywords": ["spam"]}));
    let m = &mut f.members[0];
    for (kind, b) in [
        ("automod.rules.list", json!({})),
        ("automod.rules.create", body.clone()),
    ] {
        assert_eq!(
            code(&m.call(&mut net, kind, None, b)),
            "FORBIDDEN",
            "{kind}"
        );
    }
    // MANAGE_SAFETY is not enough: AutoMod is Discord's MANAGE_GUILD.
    seed_role(&net, c, m.member, P::MANAGE_SAFETY, 1);
    assert_eq!(
        code(&m.call(&mut net, "automod.rules.create", None, body.clone())),
        "FORBIDDEN"
    );
    seed_role(&net, c, m.member, P::MANAGE_COMMUNITY, 2);
    let made = ok(&m.call(&mut net, "automod.rules.create", None, body));
    assert_eq!(made["enabled"], true);
    assert_eq!(made["creator_id"], json!(m.member.unwrap()));
    let id = made["rule_id"].clone();
    let listed = ok(&m.call(&mut net, "automod.rules.list", None, json!({})));
    assert_eq!(listed["rules"], json!([made]));
    let other = &mut f.members[1];
    let update = json!({"rule_id": id, "enabled": false});
    assert_eq!(
        code(&other.call(&mut net, "automod.rules.update", None, update.clone())),
        "FORBIDDEN"
    );
    let changed = ok(&f.owner.call(&mut net, "automod.rules.update", None, update));
    assert_eq!(changed["enabled"], false);
    ok(&f.owner.call(
        &mut net,
        "automod.rules.delete",
        None,
        json!({"rule_id": id}),
    ));
    assert_eq!(
        code(&f.owner.call(
            &mut net,
            "automod.rules.delete",
            None,
            json!({"rule_id": id})
        )),
        "NOT_FOUND"
    );
    let actions = audit_actions(&net, c);
    let automod: Vec<&String> = actions
        .iter()
        .filter(|a| a.starts_with("automod."))
        .collect();
    assert_eq!(
        automod,
        [
            "automod.rule_create",
            "automod.rule_update",
            "automod.rule_delete"
        ]
    );
}

#[test]
fn rule_changes_reach_managers_only() {
    let mut net = Net::new();
    let mut f = community(&mut net, "Events", 2);
    let c = f.genesis.community_id;
    seed_role(&net, c, f.members[0].member, P::MANAGE_COMMUNITY, 1);
    let made = keyword_rule(&mut net, &mut f.owner, &["spam"], "no spam", None);
    let id = made["rule_id"].clone();
    ok(&f.owner.call(
        &mut net,
        "automod.rules.delete",
        None,
        json!({"rule_id": id}),
    ));
    f.owner.pull(&mut net);
    f.members[0].pull(&mut net);
    f.members[1].pull(&mut net);
    for who in [&f.owner, &f.members[0]] {
        let heard = who.events_of("automod.rules_updated");
        assert_eq!(heard.len(), 2);
        assert_eq!(heard[0]["stream"], "member");
        assert_eq!(heard[0]["body"]["rule"], made);
        assert_eq!(heard[1]["body"], json!({"rule_id": id}));
    }
    assert!(f.members[1].events_of("automod.rules_updated").is_empty());
}

#[test]
fn the_audit_entry_names_the_rule_and_its_changes() {
    let mut net = Net::new();
    let mut f = community(&mut net, "Audit", 0);
    let made = keyword_rule(&mut net, &mut f.owner, &["spam"], "no spam", None);
    ok(&f.owner.call(
        &mut net,
        "automod.rules.update",
        None,
        json!({"rule_id": made["rule_id"], "name": "renamed"}),
    ));
    let page = ok(&f.owner.call(
        &mut net,
        "audit.list",
        None,
        json!({"limit": 10, "action": "automod.rule_update"}),
    ));
    let entry = &page["entries"][0];
    assert_eq!(
        entry["target"],
        json!({"t": "automod_rule", "c": made["rule_id"]})
    );
    assert_eq!(
        entry["changes"],
        json!([{"field": "name", "old": "words", "new": "renamed"}])
    );
}

#[test]
fn a_community_has_at_most_ten_rules() {
    let mut net = Net::new();
    let mut f = community(&mut net, "Limit", 0);
    let body = create_body(json!({"t": "mention_spam", "max_mentions": 5}));
    for _ in 0..AUTOMOD_RULES_MAX {
        ok(&f
            .owner
            .call(&mut net, "automod.rules.create", None, body.clone()));
    }
    let over = f.owner.call(&mut net, "automod.rules.create", None, body);
    assert_eq!(code(&over), "CONFLICT");
    assert_eq!(over["error"]["reason"], "limit_reached");
}

#[test]
fn bad_patterns_and_shapes_are_refused_at_save() {
    let mut net = Net::new();
    let mut f = community(&mut net, "Refusals", 0);
    let refused = |net: &mut Net, f: &mut support::Fixture, body: Value| {
        let resp = f.owner.call(net, "automod.rules.create", None, body);
        (
            code(&resp),
            resp["error"]["field"]
                .as_str()
                .unwrap_or_default()
                .to_owned(),
        )
    };
    let regex = |p: &str| create_body(json!({"t": "keyword", "regex": [p]}));
    for p in [r"(?=x)y", r"(a)\1", r"[unclosed", r"\w{500}\w{500}"] {
        assert_eq!(
            refused(&mut net, &mut f, regex(p)),
            ("BAD_REQUEST".to_owned(), "trigger.regex".to_owned()),
            "{p}"
        );
    }
    // Too long, too many.
    let long = "a".repeat(261);
    assert_eq!(
        refused(&mut net, &mut f, regex(&long)).0,
        "PAYLOAD_TOO_LARGE"
    );
    let eleven: Vec<String> = (0..11).map(|i| format!("a{i}")).collect();
    let many = create_body(json!({"t": "keyword", "regex": eleven}));
    assert_eq!(refused(&mut net, &mut f, many).0, "PAYLOAD_TOO_LARGE");
    // Wildcards only at the ends; a keyword with nothing left once normalised.
    let middle = create_body(json!({"t": "keyword", "keywords": ["a*b"]}));
    assert_eq!(refused(&mut net, &mut f, middle).1, "trigger.keywords");
    let invisible = create_body(json!({"t": "keyword", "keywords": ["\u{200B}"]}));
    assert_eq!(refused(&mut net, &mut f, invisible).1, "trigger.keywords");
    // An unknown role, channel or alert channel; a category cannot take alerts.
    let ghost = "Kc9vQ1uN2mR8sT0pW4yZ6A";
    let trigger = json!({"t": "keyword", "keywords": ["x"]});
    let role = json!({"name": "r", "trigger": trigger, "actions": [{"t": "block"}], "exempt_roles": [ghost]});
    assert_eq!(refused(&mut net, &mut f, role).1, "exempt_roles");
    let ch = json!({"name": "r", "trigger": trigger, "actions": [{"t": "block"}], "exempt_channels": [ghost]});
    assert_eq!(refused(&mut net, &mut f, ch).1, "exempt_channels");
    let cat = channel(
        &mut net,
        &mut f.owner,
        json!({"kind": {"t": "category"}, "name": "cat"}),
    );
    let alert =
        json!({"name": "r", "trigger": trigger, "actions": [{"t": "alert", "channel_id": cat}]});
    assert_eq!(refused(&mut net, &mut f, alert).1, "actions.channel_id");
    // Actions: at least one, each kind once, a timeout within 28 days.
    let none = json!({"name": "r", "trigger": trigger, "actions": []});
    assert_eq!(refused(&mut net, &mut f, none).1, "actions");
    let twice =
        json!({"name": "r", "trigger": trigger, "actions": [{"t": "block"}, {"t": "block"}]});
    assert_eq!(refused(&mut net, &mut f, twice).1, "actions");
    let long_timeout = json!({"name": "r", "trigger": trigger, "actions": [{"t": "timeout", "duration_s": 2_419_201}]});
    assert_eq!(
        refused(&mut net, &mut f, long_timeout).1,
        "actions.duration_s"
    );
    // Links take lower-case domain names.
    let upper = create_body(json!({"t": "links", "domains": ["Evil.example"]}));
    assert_eq!(refused(&mut net, &mut f, upper).1, "trigger.domains");
    // Nothing was kept.
    let listed = ok(&f
        .owner
        .call(&mut net, "automod.rules.list", None, json!({})));
    assert_eq!(listed["rules"], json!([]));
}

#[test]
fn a_trigger_keeps_its_kind_and_an_update_is_checked_like_a_create() {
    let mut net = Net::new();
    let mut f = community(&mut net, "Update", 0);
    let made = keyword_rule(&mut net, &mut f.owner, &["spam"], "no", None);
    let id = made["rule_id"].clone();
    let to_links = json!({"rule_id": id, "trigger": {"t": "links"}});
    let resp = f
        .owner
        .call(&mut net, "automod.rules.update", None, to_links);
    assert_eq!(code(&resp), "BAD_REQUEST");
    assert_eq!(resp["error"]["field"], "trigger");
    let bad = json!({"rule_id": id, "trigger": {"t": "keyword", "regex": ["(?<=a)b"]}});
    let resp = f.owner.call(&mut net, "automod.rules.update", None, bad);
    assert_eq!(resp["error"]["field"], "trigger.regex");
    let null = json!({"rule_id": id, "actions": null});
    assert_eq!(
        code(&f.owner.call(&mut net, "automod.rules.update", None, null)),
        "BAD_REQUEST"
    );
    let good = json!({"rule_id": id, "trigger": {"t": "keyword", "keywords": ["eggs"], "allow": ["eggshell"]}});
    let changed = ok(&f.owner.call(&mut net, "automod.rules.update", None, good));
    assert_eq!(changed["trigger"]["keywords"], json!(["eggs"]));
    assert_eq!(changed["created_at"], made["created_at"]);
}

#[test]
fn an_alert_channel_must_be_a_channel_of_the_community() {
    let mut net = Net::new();
    let mut f = community(&mut net, "Alert", 0);
    let log = mod_channel(&mut net, &mut f.owner);
    let made = keyword_rule(&mut net, &mut f.owner, &["spam"], "no", Some(log));
    assert_eq!(made["actions"][1], json!({"t": "alert", "channel_id": log}));
    let stored: i64 = raw(&net)
        .query_row("SELECT count(*) FROM automod_rules", [], |r| r.get(0))
        .unwrap();
    assert_eq!(stored, 1);
}

#[test]
fn an_update_checks_only_the_ids_it_gives() {
    let mut net = Net::new();
    let mut f = community(&mut net, "Stale", 0);
    let log = mod_channel(&mut net, &mut f.owner);
    let made = keyword_rule(&mut net, &mut f.owner, &["spam"], "no", Some(log));
    ok(&f
        .owner
        .call(&mut net, "channel.delete", Some(log), json!({})));
    // The alert channel is gone: turning the rule off still works.
    let off = json!({"rule_id": made["rule_id"], "enabled": false});
    ok(&f.owner.call(&mut net, "automod.rules.update", None, off));
    let again = json!({"rule_id": made["rule_id"], "actions": made["actions"]});
    let resp = f.owner.call(&mut net, "automod.rules.update", None, again);
    assert_eq!(resp["error"]["field"], "actions.channel_id");
}
