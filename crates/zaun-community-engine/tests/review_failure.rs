//! When a review bot cannot answer (§8.13 "Review"): the community's `review_failure`
//! decides. `open` (the default) publishes, `closed` refuses with
//! `BLOCKED{reason: "review unavailable"}`; only the owner sets it.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use crate::review_kit;
use crate::support;

use review_kit::{failure, history, one_review, post, reviews, setup, verdict};
use serde_json::json;
use support::{code, ok};
use zaun_community_engine::review::Verdict;

/// The default timeout, `[bots] review_timeout_ms`.
const TIMEOUT: u64 = 3_000;

#[test]
fn a_timeout_publishes_under_open() {
    let (mut net, _files, mut f, _cards) = setup(1, 1);
    let ch = f.general;
    let mut m = f.members.remove(0);
    let (rid, _) = post(&mut net, &mut m, ch, "slow bot");
    one_review(&mut net);
    net.advance(TIMEOUT - 1);
    m.pull(&mut net);
    assert!(m.take_response(rid).is_none(), "not before the deadline");
    assert_eq!(net.engine.next_deadline_ms(), Some(net.clock_now() + 1));
    net.advance(1);
    m.pull(&mut net);
    ok(&m.take_response(rid).expect("published at the deadline"));
    assert_eq!(history(&mut net, &mut f.owner, ch), ["slow bot"]);
}

#[test]
fn a_timeout_refuses_under_closed() {
    let (mut net, _files, mut f, _cards) = setup(1, 1);
    failure(&mut net, &mut f, "closed");
    let ch = f.general;
    let mut m = f.members.remove(0);
    let (rid, _) = post(&mut net, &mut m, ch, "slow bot");
    let (b, id, _) = one_review(&mut net);
    net.advance(TIMEOUT);
    m.pull(&mut net);
    let resp = m.take_response(rid).expect("refused at the deadline");
    assert_eq!(code(&resp), "BLOCKED");
    assert_eq!(resp["error"]["reason"], "review unavailable");
    assert!(history(&mut net, &mut f.owner, ch).is_empty());
    // A verdict after the deadline changes nothing.
    verdict(&mut net, id, b, Verdict::Allow);
    assert!(history(&mut net, &mut f.owner, ch).is_empty());
}

#[test]
fn an_unavailable_bot_follows_the_policy() {
    let (mut net, _files, mut f, _cards) = setup(1, 1);
    let ch = f.general;
    let mut m = f.members.remove(0);
    let (rid, _) = post(&mut net, &mut m, ch, "crash");
    let (b, id, _) = one_review(&mut net);
    verdict(&mut net, id, b, Verdict::Unavailable);
    m.pull(&mut net);
    ok(&m.take_response(rid).unwrap());
    failure(&mut net, &mut f, "closed");
    let (rid, _) = post(&mut net, &mut m, ch, "crash again");
    let (b, id, _) = one_review(&mut net);
    verdict(&mut net, id, b, Verdict::Unavailable);
    m.pull(&mut net);
    assert_eq!(code(&m.take_response(rid).unwrap()), "BLOCKED");
}

#[test]
fn a_disabled_review_bot_is_skipped_at_once_under_open_and_blocks_under_closed() {
    let (mut net, _files, mut f, cards) = setup(1, 1);
    let ch = f.general;
    ok(&f.owner.call(
        &mut net,
        "bot.disable",
        None,
        json!({"bot_id": cards[0]["bot_id"]}),
    ));
    let mut m = f.members.remove(0);
    let (_, now) = post(&mut net, &mut m, ch, "nobody reviews");
    ok(&now.expect("answered at once"));
    assert!(reviews(&mut net).is_empty());
    failure(&mut net, &mut f, "closed");
    let (_, now) = post(&mut net, &mut m, ch, "nobody reviews");
    let resp = now.expect("refused at once");
    assert_eq!(code(&resp), "BLOCKED");
    assert_eq!(resp["error"]["reason"], "review unavailable");
}

#[test]
fn a_bot_disabled_while_it_holds_a_post_releases_it() {
    let (mut net, _files, mut f, cards) = setup(1, 1);
    let ch = f.general;
    let mut m = f.members.remove(0);
    let (rid, _) = post(&mut net, &mut m, ch, "held");
    one_review(&mut net);
    ok(&f.owner.call(
        &mut net,
        "bot.disable",
        None,
        json!({"bot_id": cards[0]["bot_id"]}),
    ));
    // The 1 s pass notices it, well before the 3 s deadline.
    net.advance(1_000);
    m.pull(&mut net);
    ok(&m.take_response(rid).expect("released once the bot stopped"));
}

#[test]
fn only_the_owner_changes_review_failure() {
    let (mut net, _files, mut f, _cards) = setup(1, 0);
    let mut admin = f.members.remove(0);
    let role = ok(&f.owner.call(
        &mut net,
        "role.create",
        None,
        json!({"name": "admin", "permissions": (1u64 << 12).to_string()}),
    ));
    ok(&f.owner.call(
        &mut net,
        "member.roles.update",
        None,
        json!({"member_id": admin.member, "add": [role["role_id"]], "remove": []}),
    ));
    let resp = admin.call(
        &mut net,
        "community.update",
        None,
        json!({"review_failure": "closed"}),
    );
    assert_eq!(code(&resp), "FORBIDDEN");
    // Other profile fields stay the administrator's to change.
    ok(&admin.call(
        &mut net,
        "community.update",
        None,
        json!({"default_slowmode_s": 5}),
    ));
    let set = ok(&f.owner.call(
        &mut net,
        "community.update",
        None,
        json!({"review_failure": "closed"}),
    ));
    assert_eq!(set["profile"]["review_failure"], "closed");
    let resp = admin.call(
        &mut net,
        "community.update",
        None,
        json!({"review_failure": "open"}),
    );
    assert_eq!(code(&resp), "FORBIDDEN");
    let got = ok(&admin.call(&mut net, "community.get", None, json!({})));
    assert_eq!(got["profile"]["review_failure"], "closed");
}
