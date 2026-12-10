//! An edit's mentions notify like a new message's (specification §8.5, §12): naming anyone
//! needs `SEND_MESSAGES` (clearing them does not), and they count against the member's
//! `mentions` rate limit.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use crate::support;

use serde_json::{Value, json};
use support::{Net, code, community, ok};
use zaun_community_protocol::bits::Permissions as P;
use zaun_community_protocol::ids::{MemberId, RoleId};

fn mentions(members: Value) -> Value {
    json!({ "everyone": false, "members": members, "roles": [] })
}

#[test]
fn naming_mentions_in_an_edit_needs_send_messages() {
    let mut net = Net::new();
    let mut f = community(&mut net, "Locked", 1);
    let ch = Some(f.general);
    let owner = json!(f.owner.member.unwrap());
    let m = &mut f.members[0];
    let body = json!({ "content": "hello", "mentions": mentions(json!([owner])) });
    let id = ok(&m.call(&mut net, "message.send", ch, body))["message_id"].clone();
    let deny = json!({ "set": [{ "target": { "t": "role", "c": RoleId::EVERYONE },
        "allow": "0", "deny": P::SEND_MESSAGES.bits().to_string() }], "remove": [] });
    ok(&f
        .owner
        .call(&mut net, "channel.permissions.update", ch, deny));
    let m = &mut f.members[0];
    let again =
        json!({ "message_id": id, "content": "hello", "mentions": mentions(json!([owner])) });
    assert_eq!(
        code(&m.call(&mut net, "message.edit", ch, again)),
        "FORBIDDEN"
    );
    // Text alone, and clearing the mentions, stay allowed.
    ok(&m.call(
        &mut net,
        "message.edit",
        ch,
        json!({ "message_id": id, "content": "hello!" }),
    ));
    let clear = json!({ "message_id": id, "content": "hello", "mentions": mentions(json!([])) });
    ok(&m.call(&mut net, "message.edit", ch, clear));
}

#[test]
fn an_edits_mentions_count_against_the_rate_limit() {
    let mut net = Net::new();
    net.flat_standing();
    let mut f = community(&mut net, "Busy", 1);
    let ch = Some(f.general);
    let m = &mut f.members[0];
    let id =
        ok(&m.call(&mut net, "message.send", ch, json!({ "content": "hi" })))["message_id"].clone();
    // 200 mentions a minute per member (§12): four edits naming 50 each use them up.
    let fifty = || -> Value {
        (0..50)
            .map(|_| json!(MemberId::random().unwrap()))
            .collect()
    };
    for _ in 0..4 {
        let body = json!({ "message_id": id, "content": "hi", "mentions": mentions(fifty()) });
        ok(&m.call(&mut net, "message.edit", ch, body));
    }
    let body = json!({ "message_id": id, "content": "hi", "mentions": mentions(fifty()) });
    let limited = m.call(&mut net, "message.edit", ch, body);
    assert_eq!(code(&limited), "RATE_LIMITED");
    assert_eq!(limited["error"]["category"], "mentions");
}
