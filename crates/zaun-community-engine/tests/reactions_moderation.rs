//! Removing others' reactions, timeouts and message targeting (specification §8.5,
//! permissions §4.5).
#![allow(clippy::unwrap_used, clippy::expect_used)]

use crate::audit_db as db;
use crate::support;

use serde_json::{Value, json};
use support::{Net, code, community, ok};
use zaun_community_protocol::bits::Permissions as P;
use zaun_community_protocol::ids::{ChannelId, MessageId};

fn id<T: serde::de::DeserializeOwned>(v: &Value) -> T {
    serde_json::from_value(v.clone()).unwrap()
}

#[test]
fn removing_anothers_reaction_needs_manage_messages_and_h1() {
    let mut net = Net::new();
    let mut f = community(&mut net, "Mods", 2);
    let (g, c) = (f.general, f.genesis.community_id);
    let sent = ok(&f.owner.call(
        &mut net,
        "message.send",
        Some(g),
        json!({ "content": "hi" }),
    ));
    let m: MessageId = id(&sent["message_id"]);
    for who in [0, 1] {
        let add = json!({ "message_id": m, "emoji": "🔥" });
        ok(&f.members[who].call(&mut net, "reaction.add", Some(g), add));
    }
    ok(&f.owner.call(
        &mut net,
        "reaction.add",
        Some(g),
        json!({ "message_id": m, "emoji": "🔥" }),
    ));
    let target = f.members[0].member.unwrap();
    let theirs = json!({ "message_id": m, "emoji": "🔥", "member_id": target });
    let denied = f.members[1].call(&mut net, "reaction.remove", Some(g), theirs.clone());
    assert_eq!(code(&denied), "FORBIDDEN");
    assert_eq!(
        denied["error"]["missing"],
        P::MANAGE_MESSAGES.bits().to_string()
    );

    db::grant(
        &net.path,
        c,
        f.members[1].member.unwrap(),
        P::MANAGE_MESSAGES,
        50,
    );
    ok(&f.members[1].call(&mut net, "reaction.remove", Some(g), theirs.clone()));
    f.members[0].pull(&mut net);
    let removed = f.members[0].events_of("reaction.removed");
    assert_eq!(removed.len(), 1);
    assert_eq!(removed[0]["body"]["member_id"], json!(target));
    assert_eq!(removed[0]["actor_id"], json!(f.members[1].member));
    let gone = f.members[1].call(&mut net, "reaction.remove", Some(g), theirs);
    assert_eq!(code(&gone), "NOT_FOUND");

    // H1: nobody but the owner removes the owner's reaction.
    let owners = json!({ "message_id": m, "emoji": "🔥", "member_id": f.owner.member });
    let h1 = f.members[1].call(&mut net, "reaction.remove", Some(g), owners.clone());
    assert_eq!(code(&h1), "FORBIDDEN");
    assert_eq!(h1["error"]["reason"], "hierarchy");
    // The owner removes anyone's.
    let mine = json!({ "message_id": m, "emoji": "🔥", "member_id": f.members[1].member });
    ok(&f.owner.call(&mut net, "reaction.remove", Some(g), mine));
}

#[test]
fn timed_out_members_cannot_react() {
    let mut net = Net::new();
    let mut f = community(&mut net, "Quiet", 1);
    let (g, c) = (f.general, f.genesis.community_id);
    let sent = ok(&f.owner.call(
        &mut net,
        "message.send",
        Some(g),
        json!({ "content": "hi" }),
    ));
    let body = json!({ "message_id": sent["message_id"], "emoji": "😀" });
    ok(&f
        .owner
        .call(&mut net, "reaction.add", Some(g), body.clone()));
    let until = net.clock_now() + 60_000;
    db::time_out(&net.path, c, f.members[0].member.unwrap(), until);
    let resp = f.members[0].call(&mut net, "reaction.add", Some(g), body);
    assert_eq!(code(&resp), "TIMED_OUT");
    assert_eq!(resp["error"]["until"], until);
}

#[test]
fn reactions_target_live_messages_of_the_envelope_channel() {
    let mut net = Net::new();
    let mut f = community(&mut net, "Where", 1);
    let g = f.general;
    let other = ok(&f.owner.call(
        &mut net,
        "channel.create",
        None,
        json!({ "kind": { "t": "text" }, "name": "b" }),
    ));
    let other: ChannelId = id(&other["channel_id"]);
    let sent = ok(&f.owner.call(
        &mut net,
        "message.send",
        Some(g),
        json!({ "content": "hi" }),
    ));
    let body = json!({ "message_id": sent["message_id"], "emoji": "😀" });
    let wrong = f.members[0].call(&mut net, "reaction.add", Some(other), body.clone());
    assert_eq!(code(&wrong), "NOT_FOUND");
    let none = f.members[0].call(&mut net, "reaction.add", None, body.clone());
    assert_eq!(code(&none), "BAD_REQUEST");
    let del = json!({ "message_id": sent["message_id"] });
    ok(&f.owner.call(&mut net, "message.delete", Some(g), del));
    let dead = f.members[0].call(&mut net, "reaction.add", Some(g), body);
    assert_eq!(code(&dead), "NOT_FOUND");
    let unknown = json!({ "message_id": MessageId::random().unwrap(), "emoji": "😀" });
    assert_eq!(
        code(&f.members[0].call(&mut net, "reaction.add", Some(g), unknown)),
        "NOT_FOUND"
    );
}

#[test]
fn messages_below_the_members_floor_cannot_be_reacted_to() {
    let mut net = Net::new();
    let mut f = community(&mut net, "Floor", 1);
    let (g, c) = (f.general, f.genesis.community_id);
    let sent = ok(&f.owner.call(
        &mut net,
        "message.send",
        Some(g),
        json!({ "content": "old" }),
    ));
    let seq = sent["sequence"].as_u64().unwrap();
    let body = json!({ "message_id": sent["message_id"], "emoji": "😀" });
    ok(&f
        .owner
        .call(&mut net, "reaction.add", Some(g), body.clone()));
    db::set_floor(&net.path, c, f.members[0].member.unwrap(), g, seq + 1);
    let hidden = f.members[0].call(&mut net, "reaction.add", Some(g), body);
    assert_eq!(code(&hidden), "NOT_FOUND");
}
