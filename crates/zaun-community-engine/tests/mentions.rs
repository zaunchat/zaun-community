//! `message.send` honours member mentions of probation and active members only, in the order
//! sent (specification §8.5); the host looks up only the mentioned ids.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use crate::support;

use rusqlite::{Connection, params};
use serde_json::{Value, json};
use support::{Client, Net, T0, community, ok};
use zaun_community_protocol::ids::MemberId;

fn set_member(conn: &Connection, who: &Client, set: &str) {
    conn.execute(
        &format!("UPDATE members SET {set} WHERE community_id = ?1 AND member_id = ?2"),
        params![
            who.community.unwrap().as_bytes(),
            who.member.unwrap().as_bytes()
        ],
    )
    .unwrap();
}

fn id(who: &Client) -> Value {
    json!(who.member.unwrap())
}

#[test]
fn only_present_members_of_the_community_stay_mentioned_in_order() {
    let mut net = Net::new();
    let mut f = community(&mut net, "Mention", 6);
    let other = community(&mut net, "Elsewhere", 1);
    let conn = Connection::open(&net.path).unwrap();
    let m = &f.members;
    set_member(
        &conn,
        &m[1],
        &format!("state = 'probation', probation_until = {}", T0 + 3_600_000),
    );
    set_member(&conn, &m[2], "state = 'pending', joined_at = NULL");
    set_member(
        &conn,
        &m[3],
        "state = 'suspended', state_before_suspension = 'active'",
    );
    set_member(
        &conn,
        &m[4],
        "state = 'left', exit_reason = 'left', left_at = 1",
    );
    set_member(&conn, &m[5], "state = 'banned'");
    let unknown = json!(MemberId::random().unwrap());
    let sent = vec![
        id(&m[1]),
        unknown,
        id(&m[2]),
        id(&other.owner),
        id(&f.owner),
        id(&m[3]),
        id(&m[4]),
        id(&m[5]),
        id(&m[0]),
    ];
    let expected = json!([id(&m[1]), id(&f.owner), id(&m[0])]);
    let general = Some(f.general);
    let body = json!({
        "content": "hi",
        "mentions": { "everyone": false, "members": sent, "roles": [] }
    });
    ok(&f.owner.call(&mut net, "message.send", general, body));
    ok(&f.owner.call(
        &mut net,
        "message.send",
        general,
        json!({ "content": "nobody" }),
    ));
    // The live event carries the filtered list, as history does.
    let mut viewer = f.members.remove(0);
    viewer.pull(&mut net);
    let live = viewer.events_of("message.created");
    let hi = live.iter().find(|e| e["body"]["content"] == "hi").unwrap();
    assert_eq!(hi["body"]["mentions"]["members"], expected);
    let nobody = live
        .iter()
        .find(|e| e["body"]["content"] == "nobody")
        .unwrap();
    assert_eq!(nobody["body"]["mentions"]["members"], json!([]));
    let page = ok(&viewer.call(&mut net, "message.history", general, json!({ "limit": 5 })));
    let stored = page["messages"].as_array().unwrap();
    let hi = stored.iter().find(|m| m["content"] == "hi").unwrap();
    assert_eq!(hi["mentions"]["members"], expected);
    assert!(net.engine.take_diagnostics().is_empty());
}
