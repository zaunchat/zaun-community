//! `message.edit` with `mentions` (specification §8.5, §8.14): the new mentions replace the
//! old ones, honoured by the editor's permissions as `message.send` honours them;
//! `message.updated` carries them, and omits them when the edit left them unchanged.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use crate::support;

use serde_json::{Value, json};
use support::{Client, Net, code, community, ok};
use zaun_community_protocol::ids::ChannelId;

fn mentions(everyone: bool, members: Value) -> Value {
    json!({ "everyone": everyone, "members": members, "roles": [] })
}

fn send(net: &mut Net, who: &mut Client, ch: ChannelId, body: Value) -> Value {
    ok(&who.call(net, "message.send", Some(ch), body))["message_id"].clone()
}

fn edit(net: &mut Net, who: &mut Client, ch: ChannelId, body: Value) -> Value {
    who.call(net, "message.edit", Some(ch), body)
}

fn stored(net: &mut Net, who: &mut Client, ch: ChannelId, id: &Value) -> Value {
    let page = ok(&who.call(net, "message.history", Some(ch), json!({ "limit": 10 })));
    let list = page["messages"].as_array().unwrap();
    list.iter().find(|m| &m["message_id"] == id).unwrap()["mentions"].clone()
}

#[test]
fn an_edit_replaces_the_mentions_or_leaves_them() {
    let mut net = Net::new();
    let mut f = community(&mut net, "Edits", 2);
    let ch = f.general;
    let a = json!(f.members[0].member.unwrap());
    let b = json!(f.members[1].member.unwrap());
    let first = mentions(false, json!([a]));
    let id = send(
        &mut net,
        &mut f.owner,
        ch,
        json!({ "content": "hi", "mentions": first }),
    );

    // Without `mentions` they stay, and the event does not name them.
    ok(&edit(
        &mut net,
        &mut f.owner,
        ch,
        json!({ "message_id": id, "content": "hi again" }),
    ));
    assert_eq!(stored(&mut net, &mut f.owner, ch, &id), first);

    let second = mentions(true, json!([b]));
    let body = json!({ "message_id": id, "content": "hi b", "mentions": second });
    ok(&edit(&mut net, &mut f.owner, ch, body));
    assert_eq!(stored(&mut net, &mut f.owner, ch, &id), second);

    // An empty set clears them, `@everyone` included.
    let none = mentions(false, json!([]));
    let body = json!({ "message_id": id, "content": "nobody", "mentions": none });
    ok(&edit(&mut net, &mut f.owner, ch, body));
    let roles_none = json!({ "everyone": false, "members": [], "roles": [] });
    assert_eq!(stored(&mut net, &mut f.owner, ch, &id), roles_none);

    let viewer = &mut f.members[1];
    viewer.pull(&mut net);
    let updated = viewer.events_of("message.updated");
    let seen: Vec<Option<&Value>> = updated.iter().map(|e| e["body"].get("mentions")).collect();
    assert_eq!(seen, vec![None, Some(&second), Some(&none)]);
    assert!(net.engine.take_diagnostics().is_empty());
}

#[test]
fn an_edit_honours_mentions_by_the_editors_permissions() {
    let mut net = Net::new();
    let mut f = community(&mut net, "Plain", 1);
    let ch = f.general;
    let owner = json!(f.owner.member.unwrap());
    let m = &mut f.members[0];
    let id = send(&mut net, m, ch, json!({ "content": "hello" }));
    // No MENTION_EVERYONE: `everyone` is dropped, the member mention stays.
    let body = json!({ "message_id": id, "content": "hello all",
        "mentions": mentions(true, json!([owner])) });
    ok(&edit(&mut net, m, ch, body));
    assert_eq!(
        stored(&mut net, m, ch, &id),
        mentions(false, json!([owner]))
    );
    // The same member twice is refused, as in `message.send`.
    let body = json!({ "message_id": id, "content": "x",
        "mentions": mentions(false, json!([owner, owner])) });
    assert_eq!(code(&edit(&mut net, m, ch, body)), "BAD_REQUEST");
}
