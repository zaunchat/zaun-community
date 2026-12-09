//! A held command and its `request_id` (§7.3, §8.13 "Review"): a resend while it is held runs
//! nothing and asks no bot again; once decided, a resend gets the same answer; the id
//! reused for another command is a conflict; a restart drops what was held, and the resend
//! then runs afresh.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use crate::review_kit;
use crate::support;

use review_kit::{history, one_review, post, reviews, send, setup, verdict};
use serde_json::json;
use support::{code, ok};
use zaun_community_engine::review::Verdict;

/// Long enough that a resend is not taken for one whose answer is still on its way.
const QUIET: u64 = 60_000;

#[test]
fn a_resend_while_held_is_neither_run_nor_reviewed_again() {
    let (mut net, _files, mut f, _cards) = setup(1, 1);
    let ch = f.general;
    let mut m = f.members.remove(0);
    let body = json!({"content": "once", "attachments": []});
    let (rid, _) = post(&mut net, &mut m, ch, "once");
    let (b, id, _) = one_review(&mut net);
    assert!(send(&mut net, &mut m, "message.send", rid, ch, &body).is_none());
    assert!(reviews(&mut net).is_empty(), "no second review");
    verdict(&mut net, id, b, Verdict::Allow);
    m.pull(&mut net);
    let first = ok(&m.take_response(rid).unwrap());
    assert!(m.take_response(rid).is_none(), "one answer");
    // After the decision (and once its answer is no longer on its way): the same answer,
    // no second message.
    net.advance(QUIET);
    let again = ok(&send(&mut net, &mut m, "message.send", rid, ch, &body).unwrap());
    assert_eq!(again, first);
    assert_eq!(history(&mut net, &mut f.owner, ch), ["once"]);
}

#[test]
fn a_resend_after_a_block_gets_the_same_refusal() {
    let (mut net, _files, mut f, _cards) = setup(1, 1);
    let ch = f.general;
    let mut m = f.members.remove(0);
    let body = json!({"content": "bad", "attachments": []});
    let (rid, _) = post(&mut net, &mut m, ch, "bad");
    let (b, id, _) = one_review(&mut net);
    verdict(&mut net, id, b, Verdict::Block("bad word".into()));
    m.pull(&mut net);
    let first = m.take_response(rid).unwrap();
    net.advance(QUIET);
    let again = send(&mut net, &mut m, "message.send", rid, ch, &body).unwrap();
    assert_eq!(again["error"], first["error"]);
    assert!(reviews(&mut net).is_empty(), "not reviewed again");
}

#[test]
fn the_id_of_a_held_command_reused_for_another_body_is_a_conflict() {
    let (mut net, _files, mut f, _cards) = setup(1, 1);
    let ch = f.general;
    let mut m = f.members.remove(0);
    let (rid, _) = post(&mut net, &mut m, ch, "first body");
    one_review(&mut net);
    let other = json!({"content": "second body", "attachments": []});
    let resp = send(&mut net, &mut m, "message.send", rid, ch, &other).unwrap();
    assert_eq!(code(&resp), "CONFLICT");
    assert_eq!(resp["error"]["reason"], "request_id_reused");
}

#[test]
fn a_restart_drops_held_commands_and_their_resend_is_reviewed_afresh() {
    let (mut net, _files, mut f, _cards) = setup(1, 1);
    let ch = f.general;
    let mut m = f.members.remove(0);
    let body = json!({"content": "across a restart", "attachments": []});
    let (rid, _) = post(&mut net, &mut m, ch, "across a restart");
    let (b, old, _) = one_review(&mut net);
    net.restart();
    f.owner.hello(&mut net, f.owner.community);
    m.hello(&mut net, m.community);
    // The old verdict finds nothing held.
    verdict(&mut net, old, b, Verdict::Allow);
    assert!(history(&mut net, &mut f.owner, ch).is_empty());
    assert!(send(&mut net, &mut m, "message.send", rid, ch, &body).is_none());
    let (b, id, _) = one_review(&mut net);
    verdict(&mut net, id, b, Verdict::Allow);
    m.pull(&mut net);
    ok(&m.take_response(rid).unwrap());
    assert_eq!(history(&mut net, &mut f.owner, ch), ["across a restart"]);
}
