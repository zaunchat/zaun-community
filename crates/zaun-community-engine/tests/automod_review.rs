//! AutoMod runs before review bots (specification §8.17, §8.13 "Review"): a post AutoMod
//! blocks never reaches a review bot, and a post it only alerts about is alerted once,
//! however its review ends.
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod admin_common;
mod automod_kit;
mod bot_kit;
mod review_kit;
mod support;

use automod_kit::{alerts, keyword_rule, mod_channel, reason, rule, triggered};
use review_kit::{bot, history, one_review, post, reviews, setup, verdict};
use serde_json::json;
use support::{code, ok};
use zaun_community_engine::review::Verdict;

#[test]
fn a_blocked_post_never_reaches_a_review_bot() {
    let (mut net, _files, mut f, cards) = setup(1, 1);
    let c = f.genesis.community_id;
    keyword_rule(&mut net, &mut f.owner, &["spam"], "no spam", None);
    let ch = f.general;
    let mut m = f.members.remove(0);
    let (_, answer) = post(&mut net, &mut m, ch, "spam here");
    let answer = answer.expect("answered at once");
    assert_eq!(code(&answer), "BLOCKED");
    assert_eq!(reason(&answer), "no spam");
    assert!(reviews(&mut net).is_empty());
    assert_eq!(triggered(&net, c).len(), 1);
    // A clean post is still held for the bot.
    let (rid, answer) = post(&mut net, &mut m, ch, "hello");
    assert!(answer.is_none());
    let (b, id, _) = one_review(&mut net);
    assert_eq!(b, bot(&cards, 0));
    verdict(&mut net, id, b, Verdict::Allow);
    m.pull(&mut net);
    ok(&m.take_response(rid).unwrap());
}

#[test]
fn an_alerted_post_is_alerted_once_whatever_its_review_decides() {
    let (mut net, _files, mut f, _cards) = setup(1, 1);
    let c = f.genesis.community_id;
    let log = mod_channel(&mut net, &mut f.owner);
    rule(
        &mut net,
        &mut f.owner,
        json!({"name": "watch", "trigger": {"t": "keyword", "keywords": ["refund*"]},
            "actions": [{"t": "alert", "channel_id": log}]}),
    );
    let ch = f.general;
    let mut m = f.members.remove(0);
    let (rid, answer) = post(&mut net, &mut m, ch, "refunds please");
    assert!(answer.is_none(), "held for review after AutoMod");
    let (b, id, item) = one_review(&mut net);
    assert_eq!(item.content, "refunds please");
    verdict(&mut net, id, b, Verdict::Allow);
    m.pull(&mut net);
    ok(&m.take_response(rid).unwrap());
    assert_eq!(history(&mut net, &mut f.owner, ch), ["refunds please"]);
    assert_eq!(alerts(&mut net, &mut f.owner).len(), 1);
    assert_eq!(triggered(&net, c).len(), 1);
    // A blocked review keeps the alert AutoMod already posted.
    let (rid, _) = post(&mut net, &mut m, ch, "refund now");
    let (b, id, _) = one_review(&mut net);
    verdict(&mut net, id, b, Verdict::Block("nope".into()));
    m.pull(&mut net);
    assert_eq!(code(&m.take_response(rid).unwrap()), "BLOCKED");
    assert_eq!(alerts(&mut net, &mut f.owner).len(), 2);
}
