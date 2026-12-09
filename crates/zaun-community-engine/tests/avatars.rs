//! Member avatars (specification §8.3 "Avatars"): uploaded in pieces and set by hash, checked
//! by header, shown in member objects and `member.updated`, fetched by hash with
//! `expression.fetch`, reset by moderators, gone with the membership, and their images kept
//! in the expression store only while an avatar or an expression uses them.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use crate::admin_common;
use crate::expression_kit;
use crate::support;

use admin_common::raw;
use expression_kit::{avatar_upload as upload, emoji, gif, hash, host, id_of, png, png_with};
use serde_json::{Value, json};
use support::{Client, Net, code, community, ok};
use zaun_community_protocol::b64;
use zaun_community_protocol::bits::Permissions as P;
use zaun_community_protocol::crypto::content_hash;

fn image(bytes: &[u8], mime: &str, side: u32, animated: bool) -> Value {
    json!({"image": {"mime": mime, "sha3_256": hash(bytes), "width": side, "height": side,
        "animated": animated}})
}

/// `member.avatar.set` of an already uploaded image.
fn set_only(net: &mut Net, who: &mut Client, bytes: &[u8], mime: &str, side: u32) -> Value {
    let animated = mime == "image/gif";
    who.call(
        net,
        "member.avatar.set",
        None,
        image(bytes, mime, side, animated),
    )
}

/// Uploads `bytes` and sets it as the avatar.
fn set(net: &mut Net, who: &mut Client, bytes: &[u8], mime: &str, side: u32) -> Value {
    ok(&upload(net, who, bytes));
    set_only(net, who, bytes, mime, side)
}

fn remove(net: &mut Net, who: &mut Client) -> Value {
    who.call(net, "member.avatar.set", None, json!({"image": null}))
}

fn member_get(net: &mut Net, who: &mut Client, m: &Client) -> Value {
    ok(&who.call(net, "member.get", None, json!({"member_id": m.member})))
}

fn role(net: &mut Net, by: &mut Client, name: &str, bits: P) -> Value {
    let body = json!({ "name": name, "permissions": bits.bits().to_string() });
    ok(&by.call(net, "role.create", None, body))["role_id"].clone()
}

fn assign(net: &mut Net, by: &mut Client, member: &Client, role: &Value) {
    let body = json!({ "member_id": member.member, "add": [role], "remove": [] });
    ok(&by.call(net, "member.roles.update", None, body));
}

fn count(net: &Net, sql: &str) -> i64 {
    raw(net).query_row(sql, [], |r| r.get(0)).unwrap()
}

#[test]
fn a_member_sets_replaces_and_removes_its_avatar_and_others_see_it() {
    let (mut net, store) = host();
    let mut f = community(&mut net, "Faces", 2);
    let c = f.genesis.community_id;
    let (first, second) = (png(64, 64, 1), png(64, 64, 2));
    let (me, rest) = f.members.split_first_mut().unwrap();
    let mine = ok(&set(&mut net, me, &first, "image/png", 64));
    assert_eq!(
        mine["avatar"],
        json!({"hash": hash(&first), "mime": "image/png", "animated": false,
            "width": 64, "height": 64, "size": first.len()})
    );
    assert!(store.has(c, &content_hash(&first)));
    // Others see it in the member object and the member list, never with the bytes.
    let seen = member_get(&mut net, &mut rest[0], me);
    assert_eq!(seen["avatar"]["hash"], json!(hash(&first)));
    let list = ok(&rest[0].call(&mut net, "member.list", None, json!({"limit": 10})));
    let listed = list["members"]
        .as_array()
        .unwrap()
        .iter()
        .find(|m| m["member_id"] == json!(me.member))
        .unwrap()
        .clone();
    assert_eq!(listed["avatar"], mine["avatar"]);
    // And in `member.updated` (live, in the community's member batch).
    net.advance(3_000);
    rest[0].pull(&mut net);
    rest[0].ack(&mut net);
    let updates = rest[0].events_of("member.updated");
    assert_eq!(
        updates.last().unwrap()["body"]["avatar"]["hash"],
        json!(hash(&first))
    );

    // Replacing collects the old image once nothing uses it.
    let replaced = ok(&set(&mut net, me, &second, "image/png", 64));
    assert_eq!(replaced["avatar"]["hash"], json!(hash(&second)));
    net.advance(61_000);
    assert!(!store.has(c, &content_hash(&first)));
    assert!(store.has(c, &content_hash(&second)));

    // Removing: the object has no avatar, others hear it, the image goes.
    let gone = ok(&remove(&mut net, me));
    assert!(gone.get("avatar").is_none(), "{gone}");
    net.advance(61_000);
    assert!(!store.has(c, &content_hash(&second)));
    rest[0].pull(&mut net);
    let all = rest[0].events_of("member.updated");
    assert_eq!(all.len(), 3, "set, replace, remove: {all:?}");
    assert_eq!(all[1]["body"]["avatar"]["hash"], json!(hash(&second)));
    assert!(all[2]["body"].get("avatar").is_none(), "{all:?}");
    assert!(
        member_get(&mut net, &mut rest[0], me)
            .get("avatar")
            .is_none()
    );
    // Removing nothing is fine.
    ok(&remove(&mut net, me));
}

#[test]
fn an_animated_avatar_is_a_gif_or_webp_of_at_most_256_pixels() {
    let (mut net, _) = host();
    let mut f = community(&mut net, "Moving", 0);
    let o = &mut f.owner;
    let anim = gif(256, 3, 40);
    let got = ok(&set(&mut net, o, &anim, "image/gif", 256));
    assert_eq!(got["avatar"]["animated"], true);
    assert_eq!(got["avatar"]["mime"], "image/gif");
    let big = gif(257, 3, 40);
    net.advance(60_000);
    ok(&upload(&mut net, o, &big));
    let r = set_only(&mut net, o, &big, "image/gif", 257);
    assert_eq!(
        (code(&r), r["error"]["field"].clone()),
        ("BAD_REQUEST".into(), json!("width"))
    );
}

#[test]
fn images_are_checked_against_what_the_member_declares() {
    let (mut net, _) = host();
    let mut f = community(&mut net, "Checks", 0);
    let o = &mut f.owner;
    let field = |r: &Value| (code(r), r["error"]["field"].clone());
    // State-free: a still GIF, a non-square side, a side out of range.
    let pic = png(64, 64, 1);
    net.advance(60_000);
    ok(&upload(&mut net, o, &pic));
    let r = o.call(
        &mut net,
        "member.avatar.set",
        None,
        image(&pic, "image/gif", 64, false),
    );
    assert_eq!(field(&r), ("BAD_REQUEST".into(), json!("mime")));
    let mut wide = image(&pic, "image/png", 64, false);
    wide["image"]["height"] = json!(32);
    let r = o.call(&mut net, "member.avatar.set", None, wide);
    assert_eq!(field(&r), ("BAD_REQUEST".into(), json!("height")));
    let r = o.call(
        &mut net,
        "member.avatar.set",
        None,
        image(&pic, "image/png", 32, false),
    );
    assert_eq!(field(&r), ("BAD_REQUEST".into(), json!("width")));
    // Against the header: another type, another size, a still image called animated, a
    // non-square image, metadata.
    let r = o.call(
        &mut net,
        "member.avatar.set",
        None,
        image(&pic, "image/webp", 64, false),
    );
    assert_eq!(field(&r), ("BAD_REQUEST".into(), json!("mime")));
    let r = set_only(&mut net, o, &pic, "image/png", 128);
    assert_eq!(field(&r), ("BAD_REQUEST".into(), json!("width")));
    let one = gif(64, 1, 10);
    net.advance(60_000);
    ok(&upload(&mut net, o, &one));
    let r = set_only(&mut net, o, &one, "image/gif", 64);
    assert_eq!(field(&r), ("BAD_REQUEST".into(), json!("animated")));
    let tall = png(64, 128, 2);
    net.advance(60_000);
    ok(&upload(&mut net, o, &tall));
    let r = set_only(&mut net, o, &tall, "image/png", 64);
    assert_eq!(field(&r), ("BAD_REQUEST".into(), json!("height")));
    let exif = png_with(64, 64, &[3; 4], &[(b"eXIf", b"MM\0*gps")]);
    net.advance(60_000);
    ok(&upload(&mut net, o, &exif));
    let r = set_only(&mut net, o, &exif, "image/png", 64);
    assert_eq!(field(&r), ("BAD_REQUEST".into(), json!("image")));
    // A still image over 256 KiB.
    let heavy = png_with(64, 64, &vec![5; 262_144], &[]);
    net.advance(60_000);
    ok(&upload(&mut net, o, &heavy));
    let r = set_only(&mut net, o, &heavy, "image/png", 64);
    assert_eq!(
        (code(&r), r["error"]["limit"].clone()),
        ("PAYLOAD_TOO_LARGE".into(), json!(262_144))
    );
    // An upload larger than any avatar is refused at once.
    let r = o.call(
        &mut net,
        "member.avatar.upload",
        None,
        json!({"sha3_256": hash(b"x"), "size": 1_048_577, "offset": 0, "data": b64::encode(b"x")}),
    );
    assert_eq!(field(&r), ("BAD_REQUEST".into(), json!("size")));
    // Nothing staged under that hash.
    let never = png(64, 64, 9);
    let r = set_only(&mut net, o, &never, "image/png", 64);
    assert_eq!(r["error"]["reason"], "invalid_state");
}

#[test]
fn avatar_changes_take_the_profile_budget() {
    let (mut net, _) = host();
    let mut f = community(&mut net, "Budget", 0);
    let o = &mut f.owner;
    let pic = png(64, 64, 1);
    // One token for starting the upload (offset 0), one per set.
    ok(&set(&mut net, o, &pic, "image/png", 64));
    let mut n = 1;
    loop {
        let r = set_only(&mut net, o, &pic, "image/png", 64);
        if r["ok"] == false {
            assert_eq!(code(&r), "RATE_LIMITED", "{r}");
            assert_eq!(r["error"]["category"], "profile", "{r}");
            assert_eq!(r["error"]["scope"], "member", "{r}");
            break;
        }
        ok(&r);
        n += 1;
    }
    assert_eq!(
        n, 4,
        "5 profile tokens a minute: an upload start and four sets"
    );
}

#[test]
fn a_timed_out_member_cannot_change_its_avatar() {
    let (mut net, _) = host();
    let mut f = community(&mut net, "Quiet", 1);
    let m = f.members[0].member;
    let until = net.clock_now() + 600_000;
    ok(&f.owner.call(
        &mut net,
        "member.timeout",
        None,
        json!({"member_id": m, "until": until}),
    ));
    let pic = png(64, 64, 1);
    let r = upload(&mut net, &mut f.members[0], &pic);
    assert_eq!(code(&r), "TIMED_OUT", "{r}");
    let r = remove(&mut net, &mut f.members[0]);
    assert_eq!(code(&r), "TIMED_OUT", "{r}");
}

#[test]
fn a_moderator_with_manage_nicknames_resets_a_lower_member_s_avatar() {
    let (mut net, store) = host();
    let mut f = community(&mut net, "Mods", 3);
    let c = f.genesis.community_id;
    let moderator = role(&mut net, &mut f.owner, "mod", P::MANAGE_NICKNAMES);
    assert_eq!(
        count(
            &net,
            "SELECT count(*) FROM audit_log WHERE action = 'member.avatar.reset'"
        ),
        0
    );
    let (pa, pb, po) = (png(64, 64, 1), png(64, 64, 2), png(64, 64, 3));
    let [m0, m1, m2] = &mut f.members[..] else {
        unreachable!()
    };
    assign(&mut net, &mut f.owner, m0, &moderator);
    assign(&mut net, &mut f.owner, m1, &moderator);
    ok(&set(&mut net, m1, &pa, "image/png", 64));
    ok(&set(&mut net, m2, &pb, "image/png", 64));
    ok(&set(&mut net, &mut f.owner, &po, "image/png", 64));
    // Not on the owner, not on an equal, not without the bit.
    for target in [&f.owner, &*m1] {
        let r = m0.call(
            &mut net,
            "member.avatar.reset",
            None,
            json!({"member_id": target.member}),
        );
        assert_eq!(
            (code(&r), r["error"]["reason"].clone()),
            ("FORBIDDEN".into(), json!("hierarchy"))
        );
    }
    let r = m2.call(
        &mut net,
        "member.avatar.reset",
        None,
        json!({"member_id": m1.member}),
    );
    assert_eq!(code(&r), "FORBIDDEN");
    // On a lower member: gone, audited, everyone told.
    let reset = ok(&m0.call(
        &mut net,
        "member.avatar.reset",
        None,
        json!({"member_id": m2.member, "reason": "not appropriate"}),
    ));
    assert!(reset.get("avatar").is_none());
    assert_eq!(
        count(
            &net,
            "SELECT count(*) FROM audit_log WHERE action = 'member.avatar.reset' AND reason = 'not appropriate'"
        ),
        1
    );
    net.advance(61_000);
    assert!(!store.has(c, &content_hash(&pb)));
    assert!(store.has(c, &content_hash(&pa)));
    m2.pull(&mut net);
    let own = m2.events_of("member.updated");
    assert!(own.last().unwrap()["body"].get("avatar").is_none());
    // The owner resets anyone's.
    ok(&f.owner.call(
        &mut net,
        "member.avatar.reset",
        None,
        json!({"member_id": m1.member}),
    ));
    assert!(member_get(&mut net, m0, m1).get("avatar").is_none());
}

#[test]
fn avatars_are_fetched_by_hash_small_inline_large_as_files() {
    use zaun_community_engine::transport::Control;
    use zaun_community_protocol::expression::{INLINE_MAX, image_caption};
    let (mut net, _) = host();
    let mut f = community(&mut net, "Fetch", 1);
    let c = f.genesis.community_id;
    let small = png(64, 64, 1);
    let large = gif(200, 4, 30_000);
    assert!(large.len() as u64 > INLINE_MAX);
    ok(&set(&mut net, &mut f.owner, &small, "image/png", 64));
    let other = &mut f.members[0];
    ok(&set(&mut net, other, &large, "image/gif", 200));
    net.transport.controls.clear();
    let got = ok(&f.owner.call(
        &mut net,
        "expression.fetch",
        None,
        json!({"hashes": [hash(&small), hash(&large)]}),
    ));
    assert_eq!(
        b64::decode(got["parts"][0]["data"].as_str().unwrap()).unwrap(),
        small
    );
    assert_eq!(got["files"], json!([hash(&large)]));
    let h = content_hash(&large);
    assert_eq!(
        net.transport.controls,
        [Control::SendImage {
            to: f.owner.tref.clone(),
            community: c,
            sha3: h,
            caption: image_caption(&h)
        }]
    );
    // Another community never serves it.
    let mut two = community(&mut net, "Two", 0);
    let none = ok(&two.owner.call(
        &mut net,
        "expression.fetch",
        None,
        json!({"hashes": [hash(&small)]}),
    ));
    assert_eq!(none["missing"], json!([hash(&small)]));
    // Removed: missing here too, and the big image's upload goes with it.
    ok(&remove(&mut net, &mut f.members[0]));
    net.advance(61_000);
    assert!(net.transport.controls.contains(&Control::DropImage {
        community: c,
        sha3: h
    }));
    let after = ok(&f.owner.call(
        &mut net,
        "expression.fetch",
        None,
        json!({"hashes": [hash(&large)]}),
    ));
    assert_eq!(after["missing"], json!([hash(&large)]));
}

#[test]
fn a_shared_image_stays_while_an_avatar_or_an_expression_uses_it_and_across_restarts() {
    let (mut net, store) = host();
    let mut f = community(&mut net, "Shared", 2);
    let c = f.genesis.community_id;
    let pic = png(64, 64, 7);
    let h = content_hash(&pic);
    // Two members and an emoji on the same image.
    let [a, b] = &mut f.members[..] else {
        unreachable!()
    };
    ok(&set(&mut net, a, &pic, "image/png", 64));
    // The second needs no upload: the community keeps the image.
    ok(&set_only(&mut net, b, &pic, "image/png", 64));
    // Setting the store again (as a restart does) keeps what only avatars name.
    net.engine.set_expression_store(Box::new(store.clone()));
    assert!(store.has(c, &h));
    let e = id_of(&emoji(&mut net, &mut f.owner, "face", &pic));
    ok(&remove(&mut net, a));
    ok(&f.owner.call(
        &mut net,
        "expression.delete",
        None,
        json!({"expression_id": e}),
    ));
    net.advance(61_000);
    assert!(store.has(c, &h), "member b still shows it");
    ok(&remove(&mut net, &mut f.members[1]));
    net.advance(61_000);
    assert!(!store.has(c, &h));

    // An avatar outliving the emoji that shares its image.
    let pic2 = png(64, 64, 8);
    let e2 = id_of(&emoji(&mut net, &mut f.owner, "face2", &pic2));
    ok(&set_only(
        &mut net,
        &mut f.members[0],
        &pic2,
        "image/png",
        64,
    ));
    ok(&f.owner.call(
        &mut net,
        "expression.delete",
        None,
        json!({"expression_id": e2}),
    ));
    net.advance(61_000);
    assert!(store.has(c, &content_hash(&pic2)));
}

#[test]
fn leaving_kick_and_ban_drop_the_avatar_and_its_image() {
    let (mut net, store) = host();
    let mut f = community(&mut net, "Exits", 3);
    let c = f.genesis.community_id;
    let pics: Vec<Vec<u8>> = (1..=3).map(|i| png(64, 64, i)).collect();
    for (m, p) in f.members.iter_mut().zip(&pics) {
        ok(&set(&mut net, m, p, "image/png", 64));
    }
    assert_eq!(count(&net, "SELECT count(*) FROM member_avatars"), 3);
    ok(&f.members[0].call(&mut net, "community.leave", None, json!({})));
    ok(&f.owner.call(
        &mut net,
        "member.kick",
        None,
        json!({"member_id": f.members[1].member}),
    ));
    ok(&f.owner.call(
        &mut net,
        "member.ban",
        None,
        json!({"member_id": f.members[2].member, "delete_messages_s": 0}),
    ));
    assert_eq!(count(&net, "SELECT count(*) FROM member_avatars"), 0);
    net.advance(61_000);
    for p in &pics {
        assert!(!store.has(c, &content_hash(p)));
    }
}

#[test]
fn a_staged_avatar_waits_an_hour_and_goes_with_the_member() {
    let (mut net, _) = host();
    let mut f = community(&mut net, "Staged", 1);
    let pic = png(64, 64, 1);
    ok(&upload(&mut net, &mut f.members[0], &pic));
    assert_eq!(count(&net, "SELECT count(*) FROM avatar_uploads"), 1);
    net.advance(61 * 60_000);
    assert_eq!(count(&net, "SELECT count(*) FROM avatar_uploads"), 0);
    ok(&upload(&mut net, &mut f.members[0], &pic));
    ok(&f.members[0].call(&mut net, "community.leave", None, json!({})));
    assert_eq!(count(&net, "SELECT count(*) FROM avatar_uploads"), 0);
}
