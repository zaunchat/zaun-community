//! Who reviews, and how much waits (§8.13 "Review"): only hosted bots granted `review` that
//! see the channel; at most five held posts per member (then the community's
//! `review_failure` applies); DMs are not reviewed.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use crate::bot_kit;
use crate::review_kit;
use crate::support;

use bot_kit::{connect_bot, install, manifest, package};
use review_kit::{READS, failure, post, reviews, setup};
use serde_json::json;
use support::{code, ok};

/// Five posts wait at once per member (`limits::REVIEW_HELD_MAX`).
const PER_MEMBER: usize = 5;

#[test]
fn past_the_held_limit_open_publishes_unreviewed_and_closed_refuses() {
    let (mut net, _files, mut f, _cards) = setup(1, 1);
    let ch = f.general;
    let mut m = f.members.remove(0);
    for i in 0..PER_MEMBER {
        let (_, now) = post(&mut net, &mut m, ch, &format!("held {i}"));
        assert!(now.is_none());
    }
    assert_eq!(reviews(&mut net).len(), PER_MEMBER);
    let (_, now) = post(&mut net, &mut m, ch, "one too many");
    ok(&now.expect("open: published at once"));
    assert!(reviews(&mut net).is_empty(), "not reviewed");
    failure(&mut net, &mut f, "closed");
    let (_, now) = post(&mut net, &mut m, ch, "one too many again");
    let resp = now.expect("closed: refused at once");
    assert_eq!(resp["error"]["reason"], "review unavailable");
    // Another member is not held up by this one's queue.
    let (_, now) = post(&mut net, &mut f.owner, ch, "owner");
    assert!(now.is_none());
}

#[test]
fn past_the_community_limit_nobody_else_waits() {
    // 200 held at once per community: 40 members holding 5 each.
    let (mut net, _files, mut f, _cards) = setup(0, 1);
    let ch = f.general;
    let link = support::invite(&mut net, &mut f.owner);
    let mut members: Vec<_> = (0..41)
        .map(|i| {
            // Joins through one invitation are paced (`invite_redeem`).
            net.advance(5_000);
            let mut m = net.connect(&format!("m{i}"));
            ok(&m.redeem(&mut net, f.genesis.community_id, &link, &format!("m{i}")));
            m
        })
        .collect();
    let mut last = members.pop().unwrap();
    for m in &mut members {
        for i in 0..PER_MEMBER {
            // The channel's `messages` rate paces 200 posts; its waits are milliseconds,
            // far below the bots' deadline.
            loop {
                match post(&mut net, m, ch, &format!("held {i}")).1 {
                    None => break,
                    Some(r) if r["error"]["code"] == "RATE_LIMITED" => {
                        net.clock
                            .advance(r["error"]["retry_after_ms"].as_u64().unwrap());
                    }
                    Some(r) => panic!("{r}"),
                }
            }
        }
    }
    assert_eq!(reviews(&mut net).len(), 200);
    net.clock.advance(1_000);
    let (_, now) = post(&mut net, &mut last, ch, "the 201st");
    ok(&now.expect("open: published at once, unreviewed"));
    assert!(reviews(&mut net).is_empty());
}

#[test]
fn a_bot_without_the_review_grant_is_never_asked() {
    let (mut net, files, mut f, _cards) = setup(1, 0);
    bot_kit::WORLD.with(|w| *w.borrow_mut() = "zaun:bot/bot@0.4.0".to_owned());
    let app = "org.example.plain";
    let bytes = package(
        app,
        "1.0.0",
        None,
        &manifest(app, "1.0.0", READS, json!({})),
    );
    ok(&install(
        &mut net,
        &files,
        &mut f.owner,
        f.general,
        &bytes,
        json!({}),
    ));
    let app = "org.example.declined";
    let asks = manifest(app, "1.0.0", READS, json!({"review": true}));
    let bytes = package(app, "1.0.0", None, &asks);
    // The owner may decline the grant at install.
    let grants = json!({"grants": {"capabilities": {"review": false}}});
    let card = ok(&install(
        &mut net,
        &files,
        &mut f.owner,
        f.general,
        &bytes,
        grants,
    ));
    assert_eq!(card["capabilities"]["review"], false);
    net.transport.controls.clear();
    let mut m = f.members.remove(0);
    let (_, now) = post(&mut net, &mut m, f.general, "free");
    ok(&now.expect("answered at once"));
    assert!(reviews(&mut net).is_empty());
}

#[test]
fn review_needs_a_0_4_0_bot_and_a_hosted_one() {
    let (mut net, files, mut f, _cards) = setup(0, 0);
    bot_kit::WORLD.with(|w| *w.borrow_mut() = "zaun:bot/bot@0.3.0".to_owned());
    let app = "org.example.old";
    let bytes = package(
        app,
        "1.0.0",
        None,
        &manifest(app, "1.0.0", READS, json!({"review": true})),
    );
    let resp = install(&mut net, &files, &mut f.owner, f.general, &bytes, json!({}));
    assert_eq!(code(&resp), "BAD_REQUEST");
    assert_eq!(resp["error"]["field"], "manifest.capabilities.review");
    // An external bot cannot be granted it.
    let mut ext = net.connect("ext");
    let link = support::invite(&mut net, &mut f.owner);
    ok(&ext.redeem(&mut net, f.genesis.community_id, &link, "ext"));
    let card = ok(&f.owner.call(
        &mut net,
        "bot.register",
        None,
        json!({"member_id": ext.member}),
    ));
    let body = json!({"bot_id": card["bot_id"], "capabilities": {"review": true}});
    let resp = f.owner.call(&mut net, "bot.grant", None, body);
    assert_eq!(code(&resp), "BAD_REQUEST");
}

#[test]
fn a_review_bot_that_cannot_see_the_channel_is_not_asked() {
    let (mut net, _files, mut f, cards) = setup(1, 1);
    let ch = f.general;
    let hide = json!({"set": [{"target": {"t": "member", "c": cards[0]["member_id"]},
        "allow": "0", "deny": "1"}], "remove": []});
    ok(&f
        .owner
        .call(&mut net, "channel.permissions.update", Some(ch), hide));
    let mut m = f.members.remove(0);
    let (_, now) = post(&mut net, &mut m, ch, "unseen by the bot");
    ok(&now.expect("answered at once"));
    assert!(reviews(&mut net).is_empty());
}

#[test]
fn direct_messages_are_not_reviewed() {
    let (mut net, files, mut f, _cards) = setup(1, 1);
    bot_kit::WORLD.with(|w| *w.borrow_mut() = "zaun:bot/bot@0.4.0".to_owned());
    let app = "org.example.dm";
    let caps = json!({"dms": true, "review": true});
    let bytes = package(app, "1.0.0", None, &manifest(app, "1.0.0", READS, caps));
    let card = ok(&install(
        &mut net,
        &files,
        &mut f.owner,
        f.general,
        &bytes,
        json!({}),
    ));
    let c = f.owner.community.unwrap();
    let _bot = connect_bot(&mut net, &card, c);
    net.transport.controls.clear();
    let mut m = f.members.remove(0);
    let dm = ok(&m.call(
        &mut net,
        "dm.open",
        None,
        json!({"member_id": card["member_id"]}),
    ));
    let dm = serde_json::from_value(dm["channel_id"].clone()).unwrap();
    let (_, now) = post(&mut net, &mut m, dm, "just between us");
    ok(&now.expect("answered at once"));
    assert!(reviews(&mut net).is_empty());
    // A post in a channel is still reviewed.
    post(&mut net, &mut m, f.general, "public");
    assert_eq!(reviews(&mut net).len(), 1, "the first review bot is asked");
}
