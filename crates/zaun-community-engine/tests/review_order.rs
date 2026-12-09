//! Several review bots, and order (§8.13 "Review"): bots are asked one after another in
//! install order, every one must allow, the first block wins and flags add up; a channel's
//! order is its publish order, and a held or refused post takes no sequence.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use crate::bot_kit;
use crate::review_kit;
use crate::support;

use review_kit::{bot, history, one_review, post, reviews, setup, verdict};
use serde_json::json;
use support::{code, ok};
use zaun_community_engine::review::Verdict;

#[test]
fn bots_are_asked_in_install_order_and_all_must_allow() {
    let (mut net, _files, mut f, cards) = setup(1, 3);
    let ch = f.general;
    let mut m = f.members.remove(0);
    let (rid, _) = post(&mut net, &mut m, ch, "three reviews");
    for i in 0..3 {
        let (b, id, _) = one_review(&mut net);
        assert_eq!(b, bot(&cards, i), "bot {i} is asked next");
        m.pull(&mut net);
        assert!(m.take_response(rid).is_none());
        verdict(&mut net, id, b, Verdict::Allow);
    }
    m.pull(&mut net);
    ok(&m.take_response(rid).unwrap());
}

#[test]
fn the_first_block_wins_and_later_bots_are_not_asked() {
    let (mut net, _files, mut f, cards) = setup(1, 3);
    let ch = f.general;
    let mut m = f.members.remove(0);
    let (rid, _) = post(&mut net, &mut m, ch, "no");
    let (b, id, _) = one_review(&mut net);
    verdict(&mut net, id, b, Verdict::Flag("hmm".into()));
    let (b, id, _) = one_review(&mut net);
    assert_eq!(b, bot(&cards, 1));
    verdict(&mut net, id, b, Verdict::Block("second says no".into()));
    assert!(reviews(&mut net).is_empty(), "the third bot is not asked");
    m.pull(&mut net);
    let resp = m.take_response(rid).unwrap();
    assert_eq!(resp["error"]["reason"], "second says no");
    // A refused post files no report for the earlier flag.
    let list = ok(&f
        .owner
        .call(&mut net, "report.list", None, json!({"limit": 10})));
    assert!(list["reports"].as_array().unwrap().is_empty());
}

#[test]
fn flags_from_several_bots_add_up() {
    let (mut net, _files, mut f, _cards) = setup(1, 2);
    let ch = f.general;
    let mut m = f.members.remove(0);
    let (rid, _) = post(&mut net, &mut m, ch, "twice flagged");
    for reason in ["first", "second"] {
        let (b, id, _) = one_review(&mut net);
        verdict(&mut net, id, b, Verdict::Flag(reason.into()));
    }
    m.pull(&mut net);
    ok(&m.take_response(rid).unwrap());
    let list = ok(&f
        .owner
        .call(&mut net, "report.list", None, json!({"limit": 10})));
    let mut reasons: Vec<_> = list["reports"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r["description"].clone())
        .collect();
    reasons.sort_by_key(ToString::to_string);
    assert_eq!(reasons, [json!("first"), json!("second")]);
}

#[test]
fn channel_order_is_publish_order_and_a_refused_post_takes_no_sequence() {
    let (mut net, _files, mut f, _cards) = setup(1, 1);
    let ch = f.general;
    let mut m = f.members.remove(0);
    let (first, _) = post(&mut net, &mut m, ch, "sent first");
    let (_, id1, _) = one_review(&mut net);
    let (second, _) = post(&mut net, &mut m, ch, "sent second");
    let (b, id2, _) = one_review(&mut net);
    let (third, _) = post(&mut net, &mut m, ch, "refused");
    let (_, id3, _) = one_review(&mut net);
    verdict(&mut net, id2, b, Verdict::Allow);
    verdict(&mut net, id3, b, Verdict::Block("no".into()));
    verdict(&mut net, id1, b, Verdict::Allow);
    m.pull(&mut net);
    let s2 = ok(&m.take_response(second).unwrap())["sequence"]
        .as_u64()
        .unwrap();
    let s1 = ok(&m.take_response(first).unwrap())["sequence"]
        .as_u64()
        .unwrap();
    assert_eq!(code(&m.take_response(third).unwrap()), "BLOCKED");
    assert_eq!(s1, s2 + 1, "consecutive: the refused post took no sequence");
    assert_eq!(
        history(&mut net, &mut f.owner, ch),
        ["sent second", "sent first"]
    );
}

#[test]
fn moderators_and_the_owner_are_reviewed_and_the_item_shows_their_permissions() {
    let (mut net, _files, mut f, _cards) = setup(0, 1);
    let ch = f.general;
    let (rid, now) = post(&mut net, &mut f.owner, ch, "owner speaking");
    assert!(now.is_none(), "the owner is held too");
    let (b, id, item) = one_review(&mut net);
    // The owner holds every bit, MANAGE_MESSAGES among them: a bot may skip on it.
    assert_ne!(item.author_permissions & (1 << 18), 0);
    verdict(&mut net, id, b, Verdict::Allow);
    f.owner.pull(&mut net);
    ok(&f.owner.take_response(rid).unwrap());
}

#[test]
fn a_bots_own_messages_are_not_reviewed() {
    let (mut net, _files, f, cards) = setup(0, 1);
    let c = f.owner.community.unwrap();
    let mut b = bot_kit::connect_bot(&mut net, &cards[0], c);
    let (_, now) = post(&mut net, &mut b, f.general, "from the bot");
    ok(&now.expect("a bot's post is answered at once"));
    assert!(reviews(&mut net).is_empty());
}
