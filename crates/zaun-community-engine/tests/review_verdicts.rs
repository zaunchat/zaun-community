//! A review bot's verdict on a held post (§8.13 "Review"): the sender's `message.send` is
//! answered only once it is decided; allow publishes, block answers `BLOCKED{reason}` and
//! audits it, flag publishes and reports it with the bot as reporter.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use crate::review_kit;
use crate::support;

use review_kit::{bot, history, one_review, post, reviews, setup, verdict};
use serde_json::json;
use support::{code, ok};
use zaun_community_engine::review::{ReviewKind, Verdict};

#[test]
fn an_allowed_post_is_answered_and_published_under_the_id_the_bot_saw() {
    let (mut net, _files, mut f, cards) = setup(1, 1);
    let ch = f.general;
    let mut m = f.members.remove(0);
    let (rid, now) = post(&mut net, &mut m, ch, "hello there");
    assert!(now.is_none(), "a held post is not answered yet: {now:?}");
    let (b, id, item) = one_review(&mut net);
    assert_eq!(b, bot(&cards, 0));
    assert_eq!(item.kind, ReviewKind::Post);
    assert_eq!(item.content, "hello there");
    assert_eq!(item.author_id, m.member.unwrap());
    assert_eq!(item.channel_id, ch);
    assert!(item.previous_content.is_none());
    // Nobody sees anything while it is held.
    f.owner.pull(&mut net);
    assert!(f.owner.events_of("message.created").is_empty());
    verdict(&mut net, id, b, Verdict::Allow);
    m.pull(&mut net);
    let sent = ok(&m.take_response(rid).expect("answered once allowed"));
    assert_eq!(sent["message_id"], json!(item.message_id));
    f.owner.pull(&mut net);
    let created = f.owner.events_of("message.created");
    assert_eq!(created.len(), 1);
    assert_eq!(created[0]["body"]["message_id"], json!(item.message_id));
}

#[test]
fn a_blocked_post_fails_with_the_bots_reason_and_is_audited_without_its_content() {
    let (mut net, _files, mut f, cards) = setup(1, 1);
    let ch = f.general;
    let mut m = f.members.remove(0);
    let (rid, _) = post(&mut net, &mut m, ch, "a forbidden word");
    let (b, id, _) = one_review(&mut net);
    verdict(&mut net, id, b, Verdict::Block("no forbidden words".into()));
    m.pull(&mut net);
    let resp = m.take_response(rid).expect("answered once blocked");
    assert_eq!(code(&resp), "BLOCKED");
    assert_eq!(resp["error"]["reason"], "no forbidden words");
    assert!(history(&mut net, &mut f.owner, ch).is_empty());
    let audit = ok(&f
        .owner
        .call(&mut net, "audit.list", None, json!({"limit": 10})));
    let entry = audit["entries"]
        .as_array()
        .unwrap()
        .iter()
        .find(|e| e["action"] == "message.block")
        .expect("a message.block entry")
        .clone();
    assert_eq!(entry["actor_id"], cards[0]["member_id"]);
    assert_eq!(entry["target"]["c"], json!(m.member.unwrap()));
    assert_eq!(entry["reason"], "no forbidden words");
    assert!(!entry.to_string().contains("a forbidden word"), "{entry}");
}

#[test]
fn a_blocked_reason_is_cut_to_200_characters() {
    let (mut net, _files, mut f, _cards) = setup(1, 1);
    let ch = f.general;
    let mut m = f.members.remove(0);
    let (rid, _) = post(&mut net, &mut m, ch, "x");
    let (b, id, _) = one_review(&mut net);
    verdict(&mut net, id, b, Verdict::Block("é".repeat(300)));
    m.pull(&mut net);
    let resp = m.take_response(rid).unwrap();
    assert_eq!(
        resp["error"]["reason"].as_str().unwrap().chars().count(),
        200
    );
}

#[test]
fn a_flagged_post_is_published_and_reported_with_the_bot_as_reporter() {
    let (mut net, _files, mut f, cards) = setup(1, 1);
    let ch = f.general;
    let mut m = f.members.remove(0);
    let (rid, _) = post(&mut net, &mut m, ch, "borderline");
    let (b, id, _) = one_review(&mut net);
    verdict(&mut net, id, b, Verdict::Flag("looks like spam".into()));
    m.pull(&mut net);
    ok(&m.take_response(rid).unwrap());
    assert_eq!(history(&mut net, &mut f.owner, ch), ["borderline"]);
    let list = ok(&f
        .owner
        .call(&mut net, "report.list", None, json!({"limit": 10})));
    let reports = list["reports"].as_array().unwrap();
    assert_eq!(reports.len(), 1, "{list}");
    assert_eq!(reports[0]["reporter_id"], cards[0]["member_id"]);
    assert_eq!(reports[0]["description"], "looks like spam");
    assert_eq!(reports[0]["evidence"][0]["content_snapshot"], "borderline");
    f.owner.pull(&mut net);
    assert_eq!(f.owner.events_of("report.created").len(), 1);
}

#[test]
fn without_a_review_bot_a_post_is_answered_at_once() {
    let (mut net, _files, mut f, _cards) = setup(1, 0);
    let ch = f.general;
    let mut m = f.members.remove(0);
    let (_, now) = post(&mut net, &mut m, ch, "plain");
    ok(&now.expect("answered at once"));
    assert!(reviews(&mut net).is_empty());
}

#[test]
fn a_verdict_for_nothing_held_or_from_another_bot_is_dropped() {
    let (mut net, _files, mut f, cards) = setup(1, 2);
    let ch = f.general;
    let mut m = f.members.remove(0);
    let (rid, _) = post(&mut net, &mut m, ch, "wait");
    let (first, id, _) = one_review(&mut net);
    assert_eq!(first, bot(&cards, 0));
    // The second bot is not asked yet: its verdict counts for nothing.
    verdict(&mut net, id, bot(&cards, 1), Verdict::Block("early".into()));
    verdict(&mut net, id + 100, first, Verdict::Block("unknown".into()));
    m.pull(&mut net);
    assert!(m.take_response(rid).is_none());
    assert!(reviews(&mut net).is_empty());
}
