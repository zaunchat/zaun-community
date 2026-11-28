//! Helpers for the membership, rate-limit and signal tests: a community whose descriptor
//! has open admission (support's genesis is invitation-only), `membership.request`, raw
//! signals and direct database reads.
#![allow(dead_code, clippy::unwrap_used, clippy::expect_used)]

use serde_json::{Value, json};
use zaun_community_protocol::ids::{CommunityId, RequestId};
use zaun_community_protocol::signed::{AdmissionMode, Purpose, VerificationLevel};

use super::support::{Client, Net, ok, registration};

mod genesis;
pub use genesis::genesis;

/// An owner and a community with `mode`/`level`; returns the owner and the `general` id.
pub fn open_community(
    net: &mut Net,
    mode: AdmissionMode,
    level: VerificationLevel,
) -> (Client, Value) {
    let mut owner = net.connect("open-owner");
    owner.hello(net, None);
    let g = genesis(net, &owner, mode, level);
    let reg = registration(
        &owner.key,
        Purpose::CreateCommunity,
        g.community_id,
        owner.host_id.unwrap(),
        owner.challenge.unwrap(),
        net.clock_now(),
    );
    let body = json!({
        "descriptor": g.descriptor, "delegation": g.delegation,
        "member_public_key": owner.key.public_key(), "registration": reg,
        "profile": { "display_name": "owner" },
    });
    let rid = RequestId::random().unwrap();
    let resp = ok(&owner.call_with(
        net,
        "community.create",
        rid,
        Some(g.community_id),
        None,
        &body,
    ));
    owner.community = Some(g.community_id);
    owner.member = Some(serde_json::from_value(resp["member_id"].clone()).unwrap());
    (owner, resp["cursors"]["channels"][0]["channel_id"].clone())
}

/// Hello, then `membership.request` to `c` with an optional note. Returns the response.
pub fn request(net: &mut Net, who: &mut Client, c: CommunityId, note: Option<&str>) -> Value {
    who.hello(net, Some(c));
    let reg = registration(
        &who.key,
        Purpose::MembershipRequest,
        c,
        who.host_id.unwrap(),
        who.challenge.unwrap(),
        net.clock_now(),
    );
    let mut body = json!({ "member_public_key": who.key.public_key(), "registration": reg,
        "profile": { "display_name": "applicant" } });
    if let Some(n) = note {
        body["note"] = json!(n);
    }
    let resp = who.call_with(
        net,
        "membership.request",
        RequestId::random().unwrap(),
        Some(c),
        None,
        &body,
    );
    if resp["ok"] == true {
        who.community = Some(c);
        who.member = Some(serde_json::from_value(resp["body"]["member_id"].clone()).unwrap());
    }
    resp
}

/// Sends a signal (no `request_id`) in the client's community.
pub fn signal(net: &mut Net, who: &mut Client, kind: &str, channel: Option<&Value>, body: Value) {
    let mut env = json!({ "v": 1, "type": kind, "request_id": null,
        "community_id": who.community, "body": body });
    if let Some(ch) = channel {
        env["channel_id"] = ch.clone();
    }
    who.send_text(net, &env.to_string());
}

/// One integer from the host database.
pub fn count(net: &Net, sql: &str) -> i64 {
    let db = rusqlite::Connection::open(&net.path).unwrap();
    db.query_row(sql, [], |row| row.get(0)).unwrap()
}

/// Runs one statement on the host database (test set-up only).
pub fn exec(net: &Net, sql: &str) {
    let db = rusqlite::Connection::open(&net.path).unwrap();
    db.execute(sql, []).unwrap();
}

/// The member's own state, as `{t}` text (`member.get` on itself).
pub fn state_of(net: &mut Net, who: &mut Client) -> Value {
    let me = who.member;
    let resp = who.call(net, "member.get", None, json!({ "member_id": me }));
    ok(&resp)["state"]["t"].clone()
}
