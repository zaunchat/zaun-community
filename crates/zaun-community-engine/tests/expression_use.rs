//! Using custom emoji and stickers (specification §8.16): stickers on messages, custom emoji
//! as reactions, both under the channel's permissions, and what stays after a deletion.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use crate::admin_common;
use crate::expression_kit;
use crate::support;

use admin_common::raw;
use expression_kit::{emoji, host, id_of, png, sticker};
use serde_json::{Value, json};
use support::{Client, Net, code, community, ok};
use zaun_community_protocol::bits::Permissions as P;
use zaun_community_protocol::ids::{ChannelId, ExpressionId, RoleId};

fn deny_everyone(net: &mut Net, owner: &mut Client, ch: ChannelId, bits: P) {
    let target = json!({"t": "role", "c": RoleId::EVERYONE});
    ok(&owner.call(
        net,
        "channel.permissions.update",
        Some(ch),
        json!({"set": [{"target": target, "allow": "0", "deny": bits.bits().to_string()}],
            "remove": []}),
    ));
}

fn history(net: &mut Net, who: &mut Client, ch: ChannelId) -> Vec<Value> {
    let page = ok(&who.call(net, "message.history", Some(ch), json!({"limit": 50})));
    page["messages"].as_array().unwrap().clone()
}

fn markup(name: &str, id: ExpressionId) -> String {
    format!("<:{name}:{}>", id.to_b64())
}

#[test]
fn a_message_carries_up_to_three_of_the_community_s_stickers_without_text() {
    let (mut net, _) = host();
    let mut f = community(&mut net, "Stickers", 1);
    let ids: Vec<ExpressionId> = (0..4)
        .map(|i| {
            id_of(&sticker(
                &mut net,
                &mut f.owner,
                &format!("cat {i}"),
                &png(64, 64, i),
            ))
        })
        .collect();
    let ch = f.general;
    let m = &mut f.members[0];
    let sent = m.call(
        &mut net,
        "message.send",
        Some(ch),
        json!({"content": "", "sticker_ids": [ids[0], ids[1]]}),
    );
    ok(&sent);
    m.pull(&mut net);
    let created = m.events_of("message.created");
    assert_eq!(
        created.last().unwrap()["body"]["sticker_ids"],
        json!([ids[0], ids[1]])
    );
    assert_eq!(
        history(&mut net, m, ch).last().unwrap()["sticker_ids"],
        json!([ids[0], ids[1]])
    );
    let four = m.call(
        &mut net,
        "message.send",
        Some(ch),
        json!({"content": "", "sticker_ids": ids}),
    );
    assert_eq!(code(&four), "PAYLOAD_TOO_LARGE");
    let none = m.call(&mut net, "message.send", Some(ch), json!({"content": ""}));
    assert_eq!(code(&none), "BAD_REQUEST");
}

#[test]
fn only_this_community_s_stickers_go_on_a_message() {
    let (mut net, _) = host();
    let mut here = community(&mut net, "Here", 0);
    let mut there = community(&mut net, "There", 0);
    let foreign = id_of(&sticker(&mut net, &mut there.owner, "far", &png(64, 64, 1)));
    let an_emoji = id_of(&emoji(&mut net, &mut here.owner, "near", &png(8, 8, 2)));
    let ch = here.general;
    for id in [foreign, an_emoji, ExpressionId::random().unwrap()] {
        let resp = here.owner.call(
            &mut net,
            "message.send",
            Some(ch),
            json!({"content": "x", "sticker_ids": [id]}),
        );
        assert_eq!(
            (code(&resp), resp["error"]["field"].clone()),
            ("BAD_REQUEST".into(), json!("sticker_ids"))
        );
    }
}

#[test]
fn a_sticker_needs_send_messages_in_that_channel_and_nothing_more() {
    let (mut net, _) = host();
    let mut f = community(&mut net, "Perms", 1);
    let id = id_of(&sticker(&mut net, &mut f.owner, "cat", &png(64, 64, 1)));
    let ch = f.general;
    ok(&f.members[0].call(
        &mut net,
        "message.send",
        Some(ch),
        json!({"content": "", "sticker_ids": [id]}),
    ));
    deny_everyone(&mut net, &mut f.owner, ch, P::SEND_MESSAGES);
    let resp = f.members[0].call(
        &mut net,
        "message.send",
        Some(ch),
        json!({"content": "", "sticker_ids": [id]}),
    );
    assert_eq!(code(&resp), "FORBIDDEN");
}

#[test]
fn a_deleted_sticker_stays_on_old_messages_as_its_id_and_goes_with_the_message() {
    let (mut net, _) = host();
    let mut f = community(&mut net, "Placeholder", 0);
    let id = id_of(&sticker(&mut net, &mut f.owner, "cat", &png(64, 64, 1)));
    let ch = f.general;
    let sent = ok(&f.owner.call(
        &mut net,
        "message.send",
        Some(ch),
        json!({"content": "", "sticker_ids": [id]}),
    ));
    ok(&f.owner.call(
        &mut net,
        "expression.delete",
        None,
        json!({"expression_id": id}),
    ));
    assert_eq!(
        history(&mut net, &mut f.owner, ch).last().unwrap()["sticker_ids"],
        json!([id])
    );
    // Not sendable any more.
    let resp = f.owner.call(
        &mut net,
        "message.send",
        Some(ch),
        json!({"content": "", "sticker_ids": [id]}),
    );
    assert_eq!(code(&resp), "BAD_REQUEST");
    ok(&f.owner.call(
        &mut net,
        "message.delete",
        Some(ch),
        json!({"message_id": sent["message_id"]}),
    ));
    let left: i64 = raw(&net)
        .query_row("SELECT count(*) FROM message_stickers", [], |r| r.get(0))
        .unwrap();
    assert_eq!(left, 0);
}

#[test]
fn a_custom_emoji_reaction_keeps_one_text_and_count_across_a_rename() {
    let (mut net, _) = host();
    let mut f = community(&mut net, "React", 2);
    let id = id_of(&emoji(&mut net, &mut f.owner, "wave", &png(8, 8, 1)));
    let ch = f.general;
    let msg = ok(&f
        .owner
        .call(&mut net, "message.send", Some(ch), json!({"content": "hi"})))["message_id"]
        .clone();
    // Written as animated, it is stored as the emoji is: not animated.
    let animated = format!("<a:wave:{}>", id.to_b64());
    ok(&f.members[0].call(
        &mut net,
        "reaction.add",
        Some(ch),
        json!({"message_id": msg, "emoji": animated}),
    ));
    ok(&f.owner.call(
        &mut net,
        "expression.update",
        None,
        json!({"expression_id": id, "name": "hello"}),
    ));
    ok(&f.members[1].call(
        &mut net,
        "reaction.add",
        Some(ch),
        json!({"message_id": msg, "emoji": markup("hello", id)}),
    ));
    f.members[1].pull(&mut net);
    let added = f.members[1].events_of("reaction.added");
    assert!(
        added
            .iter()
            .all(|e| e["body"]["emoji"] == markup("wave", id)),
        "{added:?}"
    );
    let shown = history(&mut net, &mut f.owner, ch);
    assert_eq!(
        shown.last().unwrap()["reactions"],
        json!([{"emoji": markup("wave", id), "count": 2, "me": false}])
    );
    // Removed by id, whatever name it is written with.
    ok(&f.members[1].call(
        &mut net,
        "reaction.remove",
        Some(ch),
        json!({"message_id": msg, "emoji": markup("hello", id)}),
    ));
    let shown = history(&mut net, &mut f.owner, ch);
    assert_eq!(shown.last().unwrap()["reactions"][0]["count"], 1);
}

#[test]
fn a_reaction_names_one_of_this_community_s_emoji_under_add_reactions() {
    let (mut net, _) = host();
    let mut f = community(&mut net, "Mine", 1);
    let mut other = community(&mut net, "Other", 0);
    let foreign = id_of(&emoji(&mut net, &mut other.owner, "far", &png(8, 8, 1)));
    let a_sticker = id_of(&sticker(&mut net, &mut f.owner, "cat", &png(64, 64, 2)));
    let own = id_of(&emoji(&mut net, &mut f.owner, "near", &png(8, 8, 3)));
    let ch = f.general;
    let msg = ok(&f
        .owner
        .call(&mut net, "message.send", Some(ch), json!({"content": "hi"})))["message_id"]
        .clone();
    for text in [markup("far", foreign), markup("cat", a_sticker)] {
        let resp = f.members[0].call(
            &mut net,
            "reaction.add",
            Some(ch),
            json!({"message_id": msg, "emoji": text}),
        );
        assert_eq!(
            (code(&resp), resp["error"]["field"].clone()),
            ("BAD_REQUEST".into(), json!("emoji"))
        );
    }
    deny_everyone(&mut net, &mut f.owner, ch, P::ADD_REACTIONS);
    let resp = f.members[0].call(
        &mut net,
        "reaction.add",
        Some(ch),
        json!({"message_id": msg, "emoji": markup("near", own)}),
    );
    assert_eq!(code(&resp), "FORBIDDEN");
}
