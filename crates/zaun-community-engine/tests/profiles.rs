//! Profiles (specification §8.3 "Profiles", §8.1 "Community pictures"): member bios and
//! banners, and a community's own icon and banner, set as avatars are, shown in member objects,
//! the community profile and their events, fetched by hash, and gone with the membership.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use crate::admin_common;
use crate::expression_kit;
use crate::support;

use admin_common::raw;
use expression_kit::{hash, host, png};
use serde_json::{Value, json};
use support::{Client, Net, code, community, ok};
use zaun_community_protocol::b64;
use zaun_community_protocol::bits::Permissions as P;
use zaun_community_protocol::crypto::content_hash;
use zaun_community_protocol::expression::UPLOAD_CHUNK_MAX;

fn upload(net: &mut Net, who: &mut Client, kind: &str, slot: Option<&str>, bytes: &[u8]) -> Value {
    let mut last = Value::Null;
    for (i, piece) in bytes.chunks(UPLOAD_CHUNK_MAX).enumerate() {
        let mut body = json!({"sha3_256": hash(bytes), "size": bytes.len(),
            "offset": i * UPLOAD_CHUNK_MAX, "data": b64::encode(piece)});
        if let Some(slot) = slot {
            body["slot"] = json!(slot);
        }
        last = who.call(net, kind, None, body);
    }
    last
}

fn image(bytes: &[u8], w: u32, h: u32) -> Value {
    json!({"mime": "image/png", "sha3_256": hash(bytes), "width": w, "height": h,
        "animated": false})
}

fn set_banner(net: &mut Net, who: &mut Client, bytes: &[u8], w: u32, h: u32) -> Value {
    ok(&upload(net, who, "member.banner.upload", None, bytes));
    who.call(
        net,
        "member.profile.set",
        None,
        json!({"banner": image(bytes, w, h)}),
    )
}

fn count(net: &Net, sql: &str) -> i64 {
    raw(net).query_row(sql, [], |r| r.get(0)).unwrap()
}

fn member_get(net: &mut Net, who: &mut Client, m: &Client) -> Value {
    ok(&who.call(net, "member.get", None, json!({"member_id": m.member})))
}

#[test]
fn a_member_sets_and_clears_its_bio_and_banner_and_others_see_them() {
    let (mut net, store) = host();
    let mut f = community(&mut net, "Bios", 1);
    let c = f.genesis.community_id;
    let wide = png(900, 300, 1);
    let (me, rest) = (&mut f.owner, &mut f.members);
    let mine = ok(&me.call(
        &mut net,
        "member.profile.set",
        None,
        json!({"bio": "Maps, tea\nand *trains*."}),
    ));
    assert_eq!(mine["bio"], "Maps, tea\nand *trains*.");
    let mine = ok(&set_banner(&mut net, me, &wide, 900, 300));
    assert_eq!(
        mine["banner"],
        json!({"hash": hash(&wide), "mime": "image/png", "animated": false,
            "width": 900, "height": 300, "size": wide.len()})
    );
    assert_eq!(
        mine["bio"], "Maps, tea\nand *trains*.",
        "an absent field stays"
    );
    assert!(store.has(c, &content_hash(&wide)));
    let seen = member_get(&mut net, &mut rest[0], me);
    assert_eq!(seen["banner"]["hash"], json!(hash(&wide)));
    assert_eq!(seen["bio"], mine["bio"]);
    net.advance(3_000);
    rest[0].pull(&mut net);
    let updates = rest[0].events_of("member.updated");
    assert_eq!(updates.len(), 2, "{updates:?}");
    assert_eq!(updates[1]["body"]["banner"]["hash"], json!(hash(&wide)));

    // The banner's bytes are fetched by hash, as an avatar's.
    let got = ok(&rest[0].call(
        &mut net,
        "expression.fetch",
        None,
        json!({"hashes": [hash(&wide)]}),
    ));
    assert_eq!(
        b64::decode(got["parts"][0]["data"].as_str().unwrap()).unwrap(),
        wide
    );

    // Setting the same again says nothing; clearing both does.
    ok(&me.call(
        &mut net,
        "member.profile.set",
        None,
        json!({"bio": "Maps, tea\nand *trains*."}),
    ));
    let gone = ok(&me.call(
        &mut net,
        "member.profile.set",
        None,
        json!({"bio": null, "banner": null}),
    ));
    assert!(
        gone.get("bio").is_none() && gone.get("banner").is_none(),
        "{gone}"
    );
    net.advance(61_000);
    assert!(!store.has(c, &content_hash(&wide)), "the old image goes");
    rest[0].pull(&mut net);
    assert_eq!(rest[0].events_of("member.updated").len(), 3);
}

#[test]
fn bios_and_banners_are_checked() {
    let (mut net, _) = host();
    let mut f = community(&mut net, "Checks", 0);
    let o = &mut f.owner;
    let field = |r: &Value| (code(r), r["error"]["field"].clone());
    let r = o.call(
        &mut net,
        "member.profile.set",
        None,
        json!({"bio": "x".repeat(191)}),
    );
    assert_eq!(field(&r), ("BAD_REQUEST".into(), json!("bio")));
    let r = o.call(
        &mut net,
        "member.profile.set",
        None,
        json!({"bio": "bell\u{7}"}),
    );
    assert_eq!(field(&r), ("BAD_REQUEST".into(), json!("bio")));
    // Not uploaded.
    let pic = png(600, 200, 1);
    let r = o.call(
        &mut net,
        "member.profile.set",
        None,
        json!({"banner": image(&pic, 600, 200)}),
    );
    assert_eq!(code(&r), "CONFLICT");
    // A header that disagrees.
    ok(&upload(&mut net, o, "member.banner.upload", None, &pic));
    let r = o.call(
        &mut net,
        "member.profile.set",
        None,
        json!({"banner": image(&pic, 900, 300)}),
    );
    assert_eq!(field(&r), ("BAD_REQUEST".into(), json!("width")));
    // Not 3:1 before anything is read.
    let r = o.call(
        &mut net,
        "member.profile.set",
        None,
        json!({"banner": image(&pic, 600, 300)}),
    );
    assert_eq!(field(&r), ("BAD_REQUEST".into(), json!("height")));
    // The avatar's staged upload is not a banner's.
    net.advance(60_000);
    let other = png(300, 100, 2);
    ok(&upload(&mut net, o, "member.avatar.upload", None, &other));
    let r = o.call(
        &mut net,
        "member.profile.set",
        None,
        json!({"banner": image(&other, 300, 100)}),
    );
    assert_eq!(code(&r), "CONFLICT");
}

#[test]
fn a_moderator_resets_a_lower_member_s_profile_and_it_is_audited() {
    let (mut net, _) = host();
    let mut f = community(&mut net, "Mods", 2);
    let body = json!({ "name": "mod", "permissions": P::MANAGE_NICKNAMES.bits().to_string() });
    let role = ok(&f.owner.call(&mut net, "role.create", None, body))["role_id"].clone();
    let [m0, m1] = &mut f.members[..] else {
        unreachable!()
    };
    ok(&f.owner.call(
        &mut net,
        "member.roles.update",
        None,
        json!({"member_id": m0.member, "add": [role], "remove": []}),
    ));
    ok(&m1.call(
        &mut net,
        "member.profile.set",
        None,
        json!({"bio": "rude words"}),
    ));
    let wide = png(300, 100, 9);
    ok(&set_banner(&mut net, m1, &wide, 300, 100));
    // Not on the owner; not without the bit.
    let r = m0.call(
        &mut net,
        "member.profile.reset",
        None,
        json!({"member_id": f.owner.member, "bio": true}),
    );
    assert_eq!(code(&r), "FORBIDDEN");
    let r = m1.call(
        &mut net,
        "member.profile.reset",
        None,
        json!({"member_id": m0.member, "bio": true}),
    );
    assert_eq!(code(&r), "FORBIDDEN");
    let after = ok(&m0.call(
        &mut net,
        "member.profile.reset",
        None,
        json!({"member_id": m1.member, "bio": true, "reason": "words"}),
    ));
    assert!(after.get("bio").is_none());
    assert_eq!(
        after["banner"]["hash"],
        json!(hash(&wide)),
        "only what was asked"
    );
    let after = ok(&m0.call(
        &mut net,
        "member.profile.reset",
        None,
        json!({"member_id": m1.member, "banner": true}),
    ));
    assert!(after.get("banner").is_none());
    assert_eq!(
        count(
            &net,
            "SELECT count(*) FROM audit_log WHERE action = 'member.profile.reset'"
        ),
        2
    );
}

#[test]
fn leaving_kick_and_ban_drop_bios_and_banners() {
    let (mut net, store) = host();
    let mut f = community(&mut net, "Exits", 3);
    let c = f.genesis.community_id;
    let pics: Vec<Vec<u8>> = (1..=3).map(|i| png(300, 100, i)).collect();
    for (m, p) in f.members.iter_mut().zip(&pics) {
        ok(&m.call(
            &mut net,
            "member.profile.set",
            None,
            json!({"bio": "hello"}),
        ));
        ok(&set_banner(&mut net, m, p, 300, 100));
    }
    assert_eq!(count(&net, "SELECT count(*) FROM member_banners"), 3);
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
    assert_eq!(count(&net, "SELECT count(*) FROM member_banners"), 0);
    assert_eq!(count(&net, "SELECT count(*) FROM member_bios"), 0);
    net.advance(61_000);
    for p in &pics {
        assert!(!store.has(c, &content_hash(p)));
    }
}

#[test]
fn managers_set_the_community_icon_and_banner_and_members_see_them() {
    let (mut net, store) = host();
    let mut f = community(&mut net, "Pictures", 1);
    let c = f.genesis.community_id;
    let (icon, banner) = (png(128, 128, 1), png(1500, 500, 2));
    let o = &mut f.owner;
    // A member without MANAGE_COMMUNITY may not stage one.
    let r = upload(
        &mut net,
        &mut f.members[0],
        "community.picture.upload",
        Some("icon"),
        &icon,
    );
    assert_eq!(code(&r), "FORBIDDEN");
    ok(&upload(
        &mut net,
        o,
        "community.picture.upload",
        Some("icon"),
        &icon,
    ));
    ok(&upload(
        &mut net,
        o,
        "community.picture.upload",
        Some("banner"),
        &banner,
    ));
    let got = ok(&o.call(
        &mut net,
        "community.update",
        None,
        json!({"icon": image(&icon, 128, 128), "banner": image(&banner, 1500, 500)}),
    ));
    assert_eq!(got["profile"]["icon"]["hash"], json!(hash(&icon)));
    assert_eq!(got["profile"]["banner"]["width"], 1500);
    assert!(store.has(c, &content_hash(&banner)));
    let info = ok(&f.members[0].call(&mut net, "community.get", None, json!({})));
    assert_eq!(info["profile"]["banner"]["hash"], json!(hash(&banner)));
    assert_eq!(info["profile"]["icon"]["size"], icon.len());
    f.members[0].pull(&mut net);
    let updated = f.members[0].events_of("community.updated");
    assert_eq!(
        updated.last().unwrap()["body"]["icon"]["hash"],
        json!(hash(&icon))
    );
    // Kept apart from the settings; audited by hash.
    let settings: String = raw(&net)
        .query_row("SELECT settings FROM communities", [], |r| r.get(0))
        .unwrap();
    assert!(!settings.contains("icon"), "{settings}");
    let changes: String = raw(&net)
        .query_row(
            "SELECT changes FROM audit_log WHERE action = 'community.update' ORDER BY seq DESC",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert!(changes.contains(&hash(&icon)), "{changes}");
    // A square banner and a wide icon are refused; clearing one keeps the other.
    let r = f.owner.call(
        &mut net,
        "community.update",
        None,
        json!({"banner": image(&icon, 128, 128)}),
    );
    assert_eq!(code(&r), "BAD_REQUEST");
    let got = ok(&f
        .owner
        .call(&mut net, "community.update", None, json!({"icon": null})));
    assert!(got["profile"].get("icon").is_none());
    assert_eq!(got["profile"]["banner"]["hash"], json!(hash(&banner)));
    net.advance(61_000);
    assert!(!store.has(c, &content_hash(&icon)));
    assert!(store.has(c, &content_hash(&banner)));
}

#[test]
fn the_welcome_echoes_the_new_capabilities() {
    let (mut net, _) = host();
    let mut f = community(&mut net, "Caps", 1);
    let c = Some(f.genesis.community_id);
    let caps = ["frag", "profiles.extended", "interaction.options"];
    let welcome = f.members[0].hello_with(&mut net, c, &caps);
    for cap in caps {
        assert!(
            welcome["capabilities"]
                .as_array()
                .unwrap()
                .contains(&json!(cap)),
            "{cap}: {welcome}"
        );
    }
}

#[test]
fn a_banner_focus_moves_without_a_new_upload_and_goes_with_the_banner() {
    let (mut net, _) = host();
    let mut f = community(&mut net, "Focus", 1);
    let wide = png(900, 300, 4);
    let o = &mut f.owner;
    // Nothing to focus yet.
    let r = o.call(
        &mut net,
        "member.profile.set",
        None,
        json!({"banner_focus": 20}),
    );
    assert_eq!(code(&r), "CONFLICT");
    ok(&upload(&mut net, o, "member.banner.upload", None, &wide));
    let got = ok(&o.call(
        &mut net,
        "member.profile.set",
        None,
        json!({"banner": image(&wide, 900, 300), "banner_focus": 20}),
    ));
    assert_eq!(got["banner_focus"], 20);
    // Alone, clamped, seen by others (5 profile changes a minute).
    net.advance(60_000);
    let got = ok(&o.call(
        &mut net,
        "member.profile.set",
        None,
        json!({"banner_focus": 250}),
    ));
    assert_eq!(got["banner_focus"], 100);
    assert_eq!(got["banner"]["hash"], json!(hash(&wide)));
    assert_eq!(
        member_get(&mut net, &mut f.members[0], &f.owner)["banner_focus"],
        100
    );
    // `null` is the middle again (absent).
    net.advance(60_000);
    let got = ok(&f.owner.call(
        &mut net,
        "member.profile.set",
        None,
        json!({"banner_focus": null}),
    ));
    assert!(got.get("banner_focus").is_none(), "{got}");
    ok(&f.owner.call(
        &mut net,
        "member.profile.set",
        None,
        json!({"banner_focus": 5}),
    ));
    let got = ok(&f.owner.call(
        &mut net,
        "member.profile.set",
        None,
        json!({"banner": null}),
    ));
    assert!(
        got.get("banner_focus").is_none(),
        "cleared with the banner: {got}"
    );

    // The community banner's focus, likewise.
    let o = &mut f.owner;
    let r = o.call(
        &mut net,
        "community.update",
        None,
        json!({"banner_focus": 10}),
    );
    assert_eq!(code(&r), "CONFLICT");
    net.advance(60_000);
    let cb = png(1500, 500, 5);
    ok(&upload(
        &mut net,
        o,
        "community.picture.upload",
        Some("banner"),
        &cb,
    ));
    ok(&o.call(
        &mut net,
        "community.update",
        None,
        json!({"banner": image(&cb, 1500, 500)}),
    ));
    let got = ok(&o.call(
        &mut net,
        "community.update",
        None,
        json!({"banner_focus": -3}),
    ));
    assert_eq!(got["profile"]["banner_focus"], 0);
    let info = ok(&f.members[0].call(&mut net, "community.get", None, json!({})));
    assert_eq!(info["profile"]["banner_focus"], 0);
    let got = ok(&f
        .owner
        .call(&mut net, "community.update", None, json!({"banner": null})));
    assert!(got["profile"].get("banner_focus").is_none());
}
