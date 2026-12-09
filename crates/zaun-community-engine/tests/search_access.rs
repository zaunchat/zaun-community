//! Who finds what with `message.search` (specification §8.5, §10.6): only messages of
//! channels the member may read now, never below its floor or under a stamped revision that
//! hides them, never deleted or edited-away text, never past retention, never another's DM.
//! Hidden messages count nowhere: not in the hits, not in the total.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use crate::search_kit;
use crate::support;

use search_kit::{call, channel_denying, find, post, set_history};
use serde_json::json;
use support::{Net, code, community, invite, ok};
use zaun_community_protocol::bits::Permissions as P;

#[test]
fn a_channel_the_member_cannot_view_is_never_searched() {
    let mut net = Net::new();
    let mut f = community(&mut net, "Hidden", 1);
    let staff = channel_denying(&mut net, &mut f.owner, "staff", P::VIEW_CHANNEL);
    post(&mut net, &mut f.owner, staff, "the zebra plan");
    post(&mut net, &mut f.owner, f.general, "a public zebra");
    assert_eq!(find(&mut net, &mut f.owner, "zebra").1, 2);
    let (hits, total) = find(&mut net, &mut f.members[0], "zebra");
    assert_eq!((hits, total), (vec!["a public zebra".to_owned()], 1));
    // Naming it answers as for a channel that does not exist.
    let named = call(
        &mut net,
        &mut f.members[0],
        json!({ "content": "zebra", "channel_ids": [staff] }),
    );
    assert_eq!(code(&named), "NOT_FOUND");
}

#[test]
fn a_channel_without_read_message_history_is_never_searched() {
    let mut net = Net::new();
    let mut f = community(&mut net, "NoHistory", 1);
    let ch = channel_denying(&mut net, &mut f.owner, "live", P::READ_MESSAGE_HISTORY);
    post(&mut net, &mut f.owner, ch, "walrus sighting");
    assert_eq!(find(&mut net, &mut f.members[0], "walrus").1, 0);
    let named = call(
        &mut net,
        &mut f.members[0],
        json!({ "content": "walrus", "channel_ids": [ch] }),
    );
    assert_eq!(code(&named), "FORBIDDEN");
}

#[test]
fn since_joined_history_from_before_joining_is_never_found() {
    let mut net = Net::new();
    let mut f = community(&mut net, "Joined", 0);
    let (ch, c) = (f.general, f.genesis.community_id);
    set_history(&mut net, &mut f.owner, ch, "since_joined");
    post(&mut net, &mut f.owner, ch, "quokka before you");
    let link = invite(&mut net, &mut f.owner);
    let mut late = net.connect("late");
    ok(&late.redeem(&mut net, c, &link, "late"));
    post(&mut net, &mut f.owner, ch, "quokka after you");
    let (hits, total) = find(&mut net, &mut late, "quokka");
    assert_eq!((hits, total), (vec!["quokka after you".to_owned()], 1));
}

#[test]
fn a_stamped_since_joined_revision_stays_hidden_after_the_channel_opens() {
    let mut net = Net::new();
    let mut f = community(&mut net, "Stamped", 0);
    let (ch, c) = (f.general, f.genesis.community_id);
    set_history(&mut net, &mut f.owner, ch, "since_joined");
    post(&mut net, &mut f.owner, ch, "aardvark under the old rule");
    set_history(&mut net, &mut f.owner, ch, "full");
    post(&mut net, &mut f.owner, ch, "aardvark under the new rule");
    let link = invite(&mut net, &mut f.owner);
    let mut late = net.connect("late");
    ok(&late.redeem(&mut net, c, &link, "late"));
    // The current policy (`full`) would show both; the stamp on the first hides it.
    let (hits, total) = find(&mut net, &mut late, "aardvark");
    assert_eq!(
        (hits, total),
        (vec!["aardvark under the new rule".to_owned()], 1)
    );
}

#[test]
fn none_shows_only_what_came_in_this_session() {
    let mut net = Net::new();
    let mut f = community(&mut net, "None", 1);
    let (ch, c) = (f.general, f.genesis.community_id);
    set_history(&mut net, &mut f.owner, ch, "none");
    post(&mut net, &mut f.owner, ch, "okapi earlier");
    f.members[0].hello(&mut net, Some(c));
    post(&mut net, &mut f.owner, ch, "okapi now");
    let (hits, total) = find(&mut net, &mut f.members[0], "okapi");
    assert_eq!((hits, total), (vec!["okapi now".to_owned()], 1));
}

#[test]
fn deleted_messages_and_edited_away_text_are_never_found() {
    let mut net = Net::new();
    let mut f = community(&mut net, "Gone", 1);
    let g = f.general;
    let gone = post(&mut net, &mut f.members[0], g, "pelican secret");
    let kept = post(&mut net, &mut f.members[0], g, "flamingo draft");
    ok(&f.members[0].call(
        &mut net,
        "message.delete",
        Some(g),
        json!({ "message_id": gone }),
    ));
    let edit = json!({ "message_id": kept, "content": "heron final" });
    ok(&f.members[0].call(&mut net, "message.edit", Some(g), edit));
    for who in [&mut f.owner, &mut f.members[0]] {
        assert_eq!(find(&mut net, who, "pelican").1, 0);
        assert_eq!(find(&mut net, who, "flamingo").1, 0);
        assert_eq!(find(&mut net, who, "heron").0, ["heron final"]);
    }
}

#[test]
fn retention_hides_old_messages_before_its_sweep_runs() {
    let mut net = Net::new();
    let mut f = community(&mut net, "Retention", 1);
    let short = json!({ "kind": { "t": "text" }, "name": "short",
        "retention": { "max_age_s": 60, "max_count": null } });
    let made = ok(&f.owner.call(&mut net, "channel.create", None, short));
    let short = serde_json::from_value(made["channel_id"].clone()).unwrap();
    let few = json!({ "kind": { "t": "text" }, "name": "few",
        "retention": { "max_age_s": null, "max_count": 1 } });
    let made = ok(&f.owner.call(&mut net, "channel.create", None, few));
    let few = serde_json::from_value(made["channel_id"].clone()).unwrap();
    post(&mut net, &mut f.owner, short, "ibis at dawn");
    post(&mut net, &mut f.owner, few, "kiwi one");
    post(&mut net, &mut f.owner, few, "kiwi two");
    // No tick: the sweep has not run, the clock alone has passed the limit.
    net.clock.advance(120_000);
    assert_eq!(find(&mut net, &mut f.members[0], "ibis").1, 0);
    assert_eq!(find(&mut net, &mut f.members[0], "kiwi").0, ["kiwi two"]);
}

#[test]
fn restrict_expensive_refuses_a_search_but_not_the_exempt() {
    let mut net = Net::new();
    let mut f = community(&mut net, "Lockdown", 1);
    post(&mut net, &mut f.owner, f.general, "lynx");
    let body = json!({ "restrictions": [{ "t": "restrict_expensive" }], "expires_in_s": 600 });
    ok(&f
        .owner
        .call(&mut net, "moderation.lockdown.enable", None, body));
    let refused = call(&mut net, &mut f.members[0], json!({ "content": "lynx" }));
    assert_eq!(code(&refused), "FORBIDDEN");
    assert_eq!(refused["error"]["reason"], "lockdown");
    assert_eq!(find(&mut net, &mut f.owner, "lynx").1, 1);
}

#[test]
fn relevance_never_moves_with_what_the_member_cannot_read() {
    let mut net = Net::new();
    let mut f = community(&mut net, "Oracle", 1);
    let g = f.general;
    post(&mut net, &mut f.owner, g, "foo foo bar");
    post(&mut net, &mut f.owner, g, "foo bar bar");
    let order = |net: &mut Net, f: &mut support::Fixture| {
        let body = json!({ "content": "foo bar", "sort": "relevance" });
        search_kit::texts(&search_kit::search(net, &mut f.members[0], body))
    };
    let before = order(&mut net, &mut f);
    // Text the member cannot see: with the index's host-wide statistics, `bar` would become
    // common and the order would flip.
    let staff = channel_denying(&mut net, &mut f.owner, "staff", P::VIEW_CHANNEL);
    for i in 0..60 {
        post(&mut net, &mut f.owner, staff, &format!("bar {i}"));
    }
    assert_eq!(order(&mut net, &mut f), before);
    assert_eq!(before.len(), 2);
}

#[test]
fn a_member_who_loses_view_channel_finds_nothing_there_any_more() {
    let mut net = Net::new();
    let mut f = community(&mut net, "Revoked", 1);
    let g = f.general;
    post(&mut net, &mut f.owner, g, "kestrel nest");
    assert_eq!(find(&mut net, &mut f.members[0], "kestrel").1, 1);
    let m0 = f.members[0].member.unwrap();
    let hide = json!({
        "set": [{ "target": { "t": "member", "c": m0 }, "allow": "0",
                  "deny": P::VIEW_CHANNEL.bits().to_string() }],
        "remove": [],
    });
    ok(&f
        .owner
        .call(&mut net, "channel.permissions.update", Some(g), hide));
    assert_eq!(find(&mut net, &mut f.members[0], "kestrel").1, 0);
    let named = call(
        &mut net,
        &mut f.members[0],
        json!({ "content": "kestrel", "channel_ids": [g] }),
    );
    assert_eq!(code(&named), "NOT_FOUND");
}
