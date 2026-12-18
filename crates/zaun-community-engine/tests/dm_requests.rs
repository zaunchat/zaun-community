//! Direct-message requests between members (specification §8.15.1): a request carries the
//! requester's signed request key; the recipient's sealed link goes to the requester only;
//! declines and blocks are not revealed; requests expire and go with their members.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use crate::admin_common::raw;
use crate::support;

use serde_json::{Value, json};
use support::{Client, Fixture, Net, code, community, ok};
use zaun_community_protocol::b64;
use zaun_community_protocol::crypto::dm_link::{DmRequestKey, DmRoute};
use zaun_community_protocol::ids::{CommunityId, MemberId};
use zaun_community_protocol::keys::PublicKey;
use zaun_community_protocol::limits::DM_REQUEST_TTL_MS;

const LINK: &str = "https://simplex.chat/i#one-time-invitation-for-the-requester";

fn setup(n: usize) -> (Net, Fixture, CommunityId) {
    let mut net = Net::new();
    let f = community(&mut net, "requests", n);
    let c = f.genesis.community_id;
    (net, f, c)
}

fn me(c: &Client) -> MemberId {
    c.member.unwrap()
}

/// Sends a request from `from` to `to`; returns the response and the request key.
fn request(
    net: &mut Net,
    c: CommunityId,
    from: &mut Client,
    to: MemberId,
) -> (Value, DmRequestKey) {
    let key = DmRequestKey::generate().unwrap();
    let route = DmRoute {
        community: c,
        from: me(from),
        to,
    };
    let sig = route.sign_request(&from.key, key.public_key()).unwrap();
    let resp = from.call(
        net,
        "dm.request.send",
        None,
        json!({
            "member_id": to,
            "note": "We met in #general",
            "kem_pk": b64::encode(key.public_key()),
            "sig": b64::encode(sig.as_bytes()),
        }),
    );
    (resp, key)
}

fn reason(resp: &Value) -> &str {
    resp["error"]["reason"].as_str().unwrap_or_default()
}

fn bytes(v: &Value) -> Vec<u8> {
    b64::decode(v.as_str().unwrap()).unwrap()
}

#[test]
fn an_accepted_request_hands_the_link_to_the_requester_only() {
    let (mut net, mut f, c) = setup(3);
    let (a, b) = (me(&f.members[0]), me(&f.members[1]));
    let (resp, key) = request(&mut net, c, &mut f.members[0], b);
    let req = ok(&resp);
    assert_eq!(req["from"], json!(a));
    assert_eq!(req["to"], json!(b));
    assert_eq!(req["note"], "We met in #general");

    // The recipient sees it, checks the signature with `from_key`, and answers.
    let bob = &mut f.members[1];
    bob.pull(&mut net);
    let created = bob.events_of("dm.request.created");
    assert_eq!(created.len(), 1);
    let body = &created[0]["body"];
    let from_key = PublicKey::from_bytes(&bytes(&body["from_key"])).unwrap();
    let route = DmRoute {
        community: c,
        from: a,
        to: b,
    };
    route
        .verify_request(&from_key, &bytes(&body["kem_pk"]), &bytes(&body["sig"]), 1)
        .unwrap();
    let incoming = ok(&bob.call(&mut net, "dm.request.list", None, json!({})));
    assert_eq!(incoming["incoming"].as_array().unwrap().len(), 1);
    let sealed = route
        .seal_link(&bob.key, &bytes(&body["kem_pk"]), LINK)
        .unwrap();
    ok(&bob.call(
        &mut net,
        "dm.request.accept",
        None,
        json!({"request_id": req["request_id"], "sealed_link": b64::encode(&sealed)}),
    ));
    // The recipient's own stream hears of it without the link.
    bob.pull(&mut net);
    let own = bob.events_of("dm.request.accepted");
    assert_eq!(own.len(), 1);
    assert!(own[0]["body"].get("sealed_link").is_none());

    // The requester opens it with the request key, under the recipient's member key.
    let alice = &mut f.members[0];
    alice.pull(&mut net);
    let accepted = alice.events_of("dm.request.accepted");
    assert_eq!(accepted.len(), 1);
    let body = &accepted[0]["body"];
    let to_key = PublicKey::from_bytes(&bytes(&body["to_key"])).unwrap();
    let link = route
        .open_link(&key, &to_key, &bytes(&body["sealed_link"]), 1)
        .unwrap();
    assert_eq!(link, LINK);

    // Nobody else heard anything, and the request is gone.
    let carol = &mut f.members[2];
    carol.pull(&mut net);
    assert!(carol.events_of("dm.request.created").is_empty());
    assert!(carol.events_of("dm.request.accepted").is_empty());
    f.owner.pull(&mut net);
    assert!(f.owner.events_of("dm.request.accepted").is_empty());
    let n: i64 = raw(&net)
        .query_row("SELECT count(*) FROM dm_requests", [], |r| r.get(0))
        .unwrap();
    assert_eq!(n, 0);
}

#[test]
fn signatures_are_checked_on_both_sides() {
    let (mut net, mut f, c) = setup(3);
    let (b, x) = (me(&f.members[1]), me(&f.members[2]));
    // A request signed by someone else's key is refused.
    let key = DmRequestKey::generate().unwrap();
    let forged = DmRoute {
        community: c,
        from: me(&f.members[0]),
        to: b,
    }
    .sign_request(&f.members[2].key, key.public_key())
    .unwrap();
    let resp = f.members[0].call(
        &mut net,
        "dm.request.send",
        None,
        json!({"member_id": b, "kem_pk": b64::encode(key.public_key()), "sig": b64::encode(forged.as_bytes())}),
    );
    assert_eq!(code(&resp), "INVALID_SIGNATURE");
    // An answer sealed by anyone but the recipient is refused.
    let (resp, _) = request(&mut net, c, &mut f.members[0], b);
    let req = ok(&resp);
    let route = DmRoute {
        community: c,
        from: me(&f.members[0]),
        to: b,
    };
    let sealed = route
        .seal_link(&f.members[2].key, &bytes(&req["kem_pk"]), LINK)
        .unwrap();
    let resp = f.members[1].call(
        &mut net,
        "dm.request.accept",
        None,
        json!({"request_id": req["request_id"], "sealed_link": b64::encode(&sealed)}),
    );
    assert_eq!(code(&resp), "INVALID_SIGNATURE");
    // Only the recipient answers.
    let sealed = route
        .seal_link(&f.members[1].key, &bytes(&req["kem_pk"]), LINK)
        .unwrap();
    let resp = f.members[2].call(
        &mut net,
        "dm.request.accept",
        None,
        json!({"request_id": req["request_id"], "sealed_link": b64::encode(&sealed)}),
    );
    assert_eq!(code(&resp), "NOT_FOUND");
    let _ = x;
}

#[test]
fn declines_and_blocks_read_as_closed_and_are_not_told() {
    let (mut net, mut f, c) = setup(2);
    let (a, b) = (me(&f.members[0]), me(&f.members[1]));
    let (resp, _) = request(&mut net, c, &mut f.members[0], b);
    let req = ok(&resp);
    // A second request to the same member, either way, is a duplicate.
    let (again, _) = request(&mut net, c, &mut f.members[0], b);
    assert_eq!(reason(&again), "duplicate");
    let (back, _) = request(&mut net, c, &mut f.members[1], a);
    assert_eq!(reason(&back), "duplicate");

    f.members[0].pull(&mut net);
    let before = f.members[0].events.len();
    ok(&f.members[1].call(
        &mut net,
        "dm.request.decline",
        None,
        json!({"request_id": req["request_id"]}),
    ));
    f.members[1].pull(&mut net);
    assert_eq!(f.members[1].events_of("dm.request.closed").len(), 1);
    // The requester hears nothing, and still sees it pending.
    f.members[0].pull(&mut net);
    assert_eq!(f.members[0].events.len(), before);
    let mine = ok(&f.members[0].call(&mut net, "dm.request.list", None, json!({})));
    assert_eq!(mine["outgoing"].as_array().unwrap().len(), 1);
    let theirs = ok(&f.members[1].call(&mut net, "dm.request.list", None, json!({})));
    assert!(theirs["incoming"].as_array().unwrap().is_empty());
    // Asking again before it expires reads as closed.
    let (again, _) = request(&mut net, c, &mut f.members[0], b);
    assert_eq!(reason(&again), "dms_closed");

    // Once it expires it is gone (the sweep tells the requester it expired), and the
    // requester may ask again.
    net.advance(DM_REQUEST_TTL_MS + 61_000);
    let mine = ok(&f.members[0].call(&mut net, "dm.request.list", None, json!({})));
    assert!(mine["outgoing"].as_array().unwrap().is_empty());
    let n: i64 = raw(&net)
        .query_row("SELECT count(*) FROM dm_requests", [], |r| r.get(0))
        .unwrap();
    assert_eq!(n, 0, "swept");
    let (resp, _) = request(&mut net, c, &mut f.members[0], b);
    let req = ok(&resp);
    // Decline and block: every later request reads the same, until unblocked.
    ok(&f.members[1].call(
        &mut net,
        "dm.request.decline",
        None,
        json!({"request_id": req["request_id"], "block": true}),
    ));
    let blocks = ok(&f.members[1].call(&mut net, "dm.block.list", None, json!({})));
    assert_eq!(blocks["member_ids"], json!([a]));
    net.advance(DM_REQUEST_TTL_MS + 61_000);
    let (again, _) = request(&mut net, c, &mut f.members[0], b);
    assert_eq!(reason(&again), "dms_closed");
    ok(&f.members[1].call(&mut net, "dm.block.remove", None, json!({"member_id": a})));
    let (resp, _) = request(&mut net, c, &mut f.members[0], b);
    ok(&resp);
}

#[test]
fn requests_off_bots_and_self_are_refused() {
    let (mut net, mut f, c) = setup(2);
    let (a, b) = (me(&f.members[0]), me(&f.members[1]));
    let s = ok(&f.members[1].call(
        &mut net,
        "member.settings.update",
        None,
        json!({"dm_requests": "nobody"}),
    ));
    assert_eq!(s["dm_requests"], "nobody");
    let (resp, _) = request(&mut net, c, &mut f.members[0], b);
    assert_eq!(reason(&resp), "dms_closed");
    let (resp, _) = request(&mut net, c, &mut f.members[0], a);
    assert_eq!(code(&resp), "BAD_REQUEST");
    let s = ok(&f.members[1].call(&mut net, "member.settings.get", None, json!({})));
    assert_eq!(s["dm_requests"], "nobody");
    assert_eq!(s["dms_from_bots"], true);
}

#[test]
fn cancelling_and_leaving_close_pending_requests() {
    let (mut net, mut f, c) = setup(3);
    let (b, x) = (me(&f.members[1]), me(&f.members[2]));
    let (resp, _) = request(&mut net, c, &mut f.members[0], b);
    let req = ok(&resp);
    ok(&f.members[0].call(
        &mut net,
        "dm.request.cancel",
        None,
        json!({"request_id": req["request_id"]}),
    ));
    f.members[1].pull(&mut net);
    let closed = f.members[1].events_of("dm.request.closed");
    assert_eq!(closed[0]["body"]["reason"], "cancelled");
    // The recipient can't answer it any more.
    let resp = f.members[1].call(
        &mut net,
        "dm.request.decline",
        None,
        json!({"request_id": req["request_id"]}),
    );
    assert_eq!(code(&resp), "NOT_FOUND");

    let (resp, _) = request(&mut net, c, &mut f.members[2], b);
    ok(&resp);
    ok(&f.members[2].call(&mut net, "community.leave", None, json!({})));
    f.members[1].pull(&mut net);
    let closed = f.members[1].events_of("dm.request.closed");
    assert_eq!(closed.last().unwrap()["body"]["reason"], "gone");
    let theirs = ok(&f.members[1].call(&mut net, "dm.request.list", None, json!({})));
    assert!(theirs["incoming"].as_array().unwrap().is_empty());
    let _ = x;
}

#[test]
fn a_member_keeps_at_most_twenty_pending() {
    let (mut net, mut f, c) = setup(22);
    net.flat_standing();
    let targets: Vec<MemberId> = f.members[1..].iter().map(me).collect();
    let mut last = Value::Null;
    for (i, t) in targets.iter().enumerate() {
        if i == 10 {
            // Ten an hour.
            let (resp, _) = request(&mut net, c, &mut f.members[0], *t);
            assert_eq!(code(&resp), "RATE_LIMITED");
        }
        if i % 10 == 0 && i > 0 {
            net.advance(3_600_000);
        }
        let (resp, _) = request(&mut net, c, &mut f.members[0], *t);
        if i < 20 {
            ok(&resp);
        }
        last = resp;
    }
    assert_eq!(reason(&last), "limit_reached");
}
