//! A held post's stickers reach the review bots (§8.13 "Review", §8.16): the item names them
//! in order, and an allowed post is published with them.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use crate::expression_kit;
use crate::review_kit;
use crate::support;

use expression_kit::{id_of, png, sticker};
use review_kit::{one_review, send, setup, verdict};
use serde_json::json;
use support::ok;
use zaun_community_engine::review::Verdict;
use zaun_community_protocol::ids::RequestId;

#[test]
fn a_held_post_s_stickers_are_in_its_review_item() {
    let (mut net, _files, mut f, _cards) = setup(1, 1);
    let ch = f.general;
    let cat = id_of(&sticker(&mut net, &mut f.owner, "cat", &png(64, 64, 1)));
    let dog = id_of(&sticker(&mut net, &mut f.owner, "dog", &png(64, 64, 2)));
    let mut m = f.members.remove(0);
    let rid = RequestId::random().unwrap();
    let body = json!({"content": "", "sticker_ids": [dog, cat]});
    assert!(send(&mut net, &mut m, "message.send", rid, ch, &body).is_none());
    let (b, id, item) = one_review(&mut net);
    assert_eq!(item.sticker_ids, vec![dog, cat]);
    verdict(&mut net, id, b, Verdict::Allow);
    m.pull(&mut net);
    ok(&m.take_response(rid).expect("answered once allowed"));
    let created = m.events_of("message.created");
    assert_eq!(
        created.last().unwrap()["body"]["sticker_ids"],
        json!([dog, cat])
    );
}
