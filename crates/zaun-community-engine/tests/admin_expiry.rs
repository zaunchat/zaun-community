//! A delegation's expiry (§4.2 field 9, §4.3 rule 4): once `expires_at` and the clock-skew
//! allowance have passed, this host no longer operates the community.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use crate::admin_common;
use crate::support;

use admin_common::*;
use serde_json::{Value, json};
use support::*;
use zaun_community_protocol::client::owner::{self, delegate, next_revision, publish_body};

const HOUR: u64 = 3_600_000;
const SKEW: u64 = 300_000;

/// Publishes a revision delegating to this host under `epoch` until `expires_at`.
fn delegate_until(
    net: &mut Net,
    f: &mut Fixture,
    root: &mut Root,
    epoch: u64,
    expires_at: Option<u64>,
) {
    let now = net.clock_now();
    let info = owner::HostInfo::new(
        net.host_public_key(),
        vec!["simplex:/contact#/?v=2&smp=test".to_owned()],
    );
    let g = delegate(
        &root.key,
        f.genesis.community_id,
        &info,
        epoch,
        expires_at,
        now,
    )
    .unwrap();
    let (signed, b) =
        publish_body(next_revision(&root.current, now), &root.key, Some(&g), None).unwrap();
    ok(&f
        .owner
        .call(net, "community.descriptor.publish", None, body(&b)));
    root.accept(&signed);
}

fn send(net: &mut Net, f: &mut Fixture, text: &str) -> Value {
    let general = f.general;
    f.members[0].call(
        net,
        "message.send",
        Some(general),
        json!({ "content": text }),
    )
}

#[test]
fn an_expired_delegation_stops_the_host() {
    let mut net = Net::new();
    let mut f = community(&mut net, "Expiring", 1);
    let c = f.genesis.community_id;
    let mut root = Root::of(&f.genesis);
    let expires = net.clock_now() + HOUR;
    delegate_until(&mut net, &mut f, &mut root, 2, Some(expires));
    let link = invite(&mut net, &mut f.owner);

    // Up to the end of the skew allowance the host still operates the community.
    net.clock.advance(HOUR + SKEW);
    ok(&send(&mut net, &mut f, "just in time"));
    net.clock.advance(1);
    let late = send(&mut net, &mut f, "too late");
    assert_eq!(code(&late), "HOST_NOT_AUTHORIZED");

    // A hello, bound or not, no longer offers the community.
    let welcome = f.members[0].hello(&mut net, None);
    assert!(welcome["descriptor"].is_null(), "{welcome}");
    let mut joiner = net.connect("joiner");
    let resp = joiner.redeem(&mut net, c, &link, "Joiner");
    assert_eq!(code(&resp), "INVITE_INVALID");
}

#[test]
fn a_renewal_published_before_expiry_keeps_the_host_operating() {
    let mut net = Net::new();
    let mut f = community(&mut net, "Renewed", 1);
    let mut root = Root::of(&f.genesis);
    let expires = net.clock_now() + HOUR;
    delegate_until(&mut net, &mut f, &mut root, 2, Some(expires));
    net.clock.advance(HOUR / 2);
    delegate_until(&mut net, &mut f, &mut root, 3, None);
    net.clock.advance(2 * HOUR);
    ok(&send(&mut net, &mut f, "still here"));
    let welcome = f.members[0].hello(&mut net, None);
    assert!(welcome["descriptor"].is_object(), "{welcome}");
}
