//! The community icon: `community.descriptor.publish` with icon bytes, `community.icon.get`.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use crate::admin_common;
use crate::support;

use admin_common::*;
use serde_json::json;
use support::*;

#[test]
fn icons_are_stored_with_a_hash_check() {
    let mut net = Net::new();
    let mut f = community(&mut net, "Icon", 1);
    let mut root = Root::of(&f.genesis);
    let none = f.members[0].call(&mut net, "community.icon.get", None, json!({}));
    assert_eq!(code(&none), "NOT_FOUND");

    let icon = png(b"first icon");
    let mut d =
        zaun_community_protocol::client::owner::next_revision(&root.current, net.clock_now());
    d.name = "Icon".into();
    let (signed, b) = zaun_community_protocol::client::owner::publish_body(
        d,
        &root.key,
        None,
        Some(icon.clone()),
    )
    .unwrap();

    // Bytes that do not hash to the descriptor's icon are refused; nothing is stored.
    let mut wrong = b.clone();
    wrong.icon = Some(png(b"another icon"));
    let resp = f
        .owner
        .call(&mut net, "community.descriptor.publish", None, body(&wrong));
    assert_eq!(code(&resp), "BAD_REQUEST");
    assert_eq!(resp["error"]["field"], "icon");
    // A new hash without the bytes is refused too.
    let mut bare = b.clone();
    bare.icon = None;
    let resp = f
        .owner
        .call(&mut net, "community.descriptor.publish", None, body(&bare));
    assert_eq!(code(&resp), "BAD_REQUEST");

    ok(&f
        .owner
        .call(&mut net, "community.descriptor.publish", None, body(&b)));
    root.accept(&signed);
    let got = ok(&f.members[0].call(&mut net, "community.icon.get", None, json!({})));
    let bytes = zaun_community_protocol::b64::decode(got["icon"].as_str().unwrap()).unwrap();
    assert_eq!(bytes, icon);

    // A later revision keeping the hash needs no bytes; one dropping it removes the icon.
    let (signed, keep) = root.revise(net.clock_now(), |d| d.description = Some("x".into()));
    ok(&f
        .owner
        .call(&mut net, "community.descriptor.publish", None, body(&keep)));
    root.accept(&signed);
    ok(&f.members[0].call(&mut net, "community.icon.get", None, json!({})));
    let (_, dropped) = root.revise(net.clock_now(), |d| d.icon = None);
    ok(&f.owner.call(
        &mut net,
        "community.descriptor.publish",
        None,
        body(&dropped),
    ));
    let gone = f.members[0].call(&mut net, "community.icon.get", None, json!({}));
    assert_eq!(code(&gone), "NOT_FOUND");
}
