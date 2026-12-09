//! A held edit (§8.13 "Review"): the old version stays visible until the edit is allowed; a
//! blocked edit leaves it as it was. The item carries the text before the edit.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use crate::review_kit;
use crate::support;

use review_kit::{history, one_review, post, send, setup, verdict};
use serde_json::json;
use support::{Client, Net, code, ok};
use zaun_community_engine::review::{ReviewKind, Verdict};
use zaun_community_protocol::ids::{ChannelId, RequestId};

/// Posts `text` as `who` through one allowing review; returns its message id.
fn posted(net: &mut Net, who: &mut Client, ch: ChannelId, text: &str) -> serde_json::Value {
    let (rid, _) = post(net, who, ch, text);
    let (b, id, _) = one_review(net);
    verdict(net, id, b, Verdict::Allow);
    who.pull(net);
    ok(&who.take_response(rid).unwrap())["message_id"].clone()
}

#[test]
fn the_old_version_stays_until_the_edit_is_allowed() {
    let (mut net, _files, mut f, _cards) = setup(1, 1);
    let ch = f.general;
    let mut m = f.members.remove(0);
    let msg = posted(&mut net, &mut m, ch, "before");
    f.owner.pull(&mut net);
    let rid = RequestId::random().unwrap();
    let body = json!({"message_id": msg, "content": "after"});
    assert!(send(&mut net, &mut m, "message.edit", rid, ch, &body).is_none());
    let (b, id, item) = one_review(&mut net);
    assert_eq!(item.kind, ReviewKind::Edit);
    assert_eq!(json!(item.message_id), msg);
    assert_eq!(item.content, "after");
    assert_eq!(item.previous_content.as_deref(), Some("before"));
    assert_eq!(history(&mut net, &mut f.owner, ch), ["before"]);
    f.owner.pull(&mut net);
    assert!(f.owner.events_of("message.updated").is_empty());
    verdict(&mut net, id, b, Verdict::Allow);
    m.pull(&mut net);
    ok(&m.take_response(rid).unwrap());
    assert_eq!(history(&mut net, &mut f.owner, ch), ["after"]);
    f.owner.pull(&mut net);
    assert_eq!(f.owner.events_of("message.updated").len(), 1);
}

#[test]
fn a_blocked_edit_leaves_the_message_as_it_was() {
    let (mut net, _files, mut f, _cards) = setup(1, 1);
    let ch = f.general;
    let mut m = f.members.remove(0);
    let msg = posted(&mut net, &mut m, ch, "kept");
    let rid = RequestId::random().unwrap();
    let body = json!({"message_id": msg, "content": "replaced by something bad"});
    send(&mut net, &mut m, "message.edit", rid, ch, &body);
    let (b, id, _) = one_review(&mut net);
    verdict(&mut net, id, b, Verdict::Block("not that".into()));
    m.pull(&mut net);
    assert_eq!(code(&m.take_response(rid).unwrap()), "BLOCKED");
    assert_eq!(history(&mut net, &mut f.owner, ch), ["kept"]);
    f.owner.pull(&mut net);
    assert!(f.owner.events_of("message.updated").is_empty());
}

#[test]
fn a_message_deleted_while_its_edit_is_held_answers_not_found() {
    let (mut net, _files, mut f, _cards) = setup(1, 1);
    let ch = f.general;
    let mut m = f.members.remove(0);
    let msg = posted(&mut net, &mut m, ch, "short-lived");
    let rid = RequestId::random().unwrap();
    let body = json!({"message_id": msg, "content": "edited"});
    send(&mut net, &mut m, "message.edit", rid, ch, &body);
    let (b, id, _) = one_review(&mut net);
    ok(&m.call(
        &mut net,
        "message.delete",
        Some(ch),
        json!({"message_id": msg}),
    ));
    // The edit runs again with every check once allowed: the message is gone.
    verdict(&mut net, id, b, Verdict::Allow);
    m.pull(&mut net);
    assert_eq!(code(&m.take_response(rid).unwrap()), "NOT_FOUND");
    assert!(history(&mut net, &mut f.owner, ch).is_empty());
}
