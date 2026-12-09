//! A sticker's related emoji is optional (specification §8.16): a sticker is made without
//! one, a present one must be a single emoji, an update can remove or set it, and an emoji
//! still takes none.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use crate::expression_kit;
use crate::support;

use expression_kit::{create, hash, host, id_of, png, upload};
use serde_json::json;
use support::{code, community, ok};

#[test]
fn a_sticker_needs_no_related_emoji_and_an_update_removes_or_sets_one() {
    let (mut net, _) = host();
    let mut f = community(&mut net, "Tags", 0);
    let o = &mut f.owner;

    let img = png(16, 16, 3);
    upload(&mut net, o, &img);
    let resp = create(
        &mut net,
        o,
        json!({"kind": {"t": "sticker"}, "name": "wave", "sha3_256": hash(&img), "mime": "image/png"}),
    );
    let made = ok(&resp);
    assert!(
        made.get("tag").is_none_or(serde_json::Value::is_null),
        "{made}"
    );
    let id = id_of(&resp);

    let set = ok(&o.call(
        &mut net,
        "expression.update",
        None,
        json!({"expression_id": id, "tag": "👋"}),
    ));
    assert_eq!(set["tag"], "👋");
    let cleared = ok(&o.call(
        &mut net,
        "expression.update",
        None,
        json!({"expression_id": id, "tag": null}),
    ));
    assert!(
        cleared.get("tag").is_none_or(serde_json::Value::is_null),
        "{cleared}"
    );
}

#[test]
fn a_present_related_emoji_is_still_one_emoji_and_emoji_take_none() {
    let (mut net, _) = host();
    let mut f = community(&mut net, "Tags", 0);
    let o = &mut f.owner;

    let img = png(16, 16, 4);
    upload(&mut net, o, &img);
    let bad = create(
        &mut net,
        o,
        json!({"kind": {"t": "sticker"}, "name": "wave", "sha3_256": hash(&img), "mime": "image/png", "tag": "abc"}),
    );
    assert_eq!(code(&bad), "BAD_REQUEST");
    assert_eq!(bad["error"]["field"], "tag");

    let emoji_img = png(16, 16, 5);
    upload(&mut net, o, &emoji_img);
    let tagged_emoji = create(
        &mut net,
        o,
        json!({"kind": {"t": "emoji"}, "name": "wave", "sha3_256": hash(&emoji_img), "mime": "image/png", "tag": "👋"}),
    );
    assert_eq!(code(&tagged_emoji), "BAD_REQUEST");
}
