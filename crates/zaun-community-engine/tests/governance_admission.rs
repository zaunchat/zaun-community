//! S9 (specification §8.9): a rejected member key waits out `membership.reject`'s
//! `cooldown_s` before it can request membership or redeem an invitation again.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use crate::membership_kit;
use crate::support;

use membership_kit::{open_community, request};
use serde_json::json;
use support::{Client, Net, code, invite, ok};
use zaun_community_protocol::signed::{AdmissionMode as Mode, VerificationLevel as Level};

/// An approval-required community, its owner, and an applicant rejected with `cooldown`.
fn rejected(net: &mut Net, cooldown: Option<u64>) -> (Client, Client) {
    let (mut owner, _) = open_community(net, Mode::ApprovalRequired, Level::None);
    let c = owner.community.unwrap();
    let mut a = net.connect("applicant");
    ok(&request(net, &mut a, c, None));
    let mut body = json!({ "member_id": a.member });
    if let Some(s) = cooldown {
        body["cooldown_s"] = json!(s);
    }
    ok(&owner.call(net, "membership.reject", None, body));
    (owner, a)
}

/// A new connection holding `who`'s member key.
fn same_key(net: &mut Net, who: &Client, name: &str) -> Client {
    let mut again = net.connect(name);
    again.key = who.key.clone();
    again
}

#[test]
fn a_rejected_key_cannot_apply_again_before_its_cooldown_ends() {
    let mut net = Net::new();
    let (mut owner, a) = rejected(&mut net, Some(3_600));
    let c = owner.community.unwrap();
    let mut again = same_key(&mut net, &a, "again");
    let r = request(&mut net, &mut again, c, None);
    assert_eq!(code(&r), "ADMISSION_CLOSED");
    let link = invite(&mut net, &mut owner);
    let mut via_invite = same_key(&mut net, &a, "via-invite");
    let r = via_invite.redeem(&mut net, c, &link, "back");
    assert_eq!(
        code(&r),
        "ADMISSION_CLOSED",
        "an invitation does not skip it"
    );
    // Another key is not affected.
    let mut other = net.connect("other");
    ok(&request(&mut net, &mut other, c, None));

    net.advance(3_600_000);
    let mut later = same_key(&mut net, &a, "later");
    let r = ok(&request(&mut net, &mut later, c, None));
    assert_eq!(r["member_id"], json!(a.member), "same key, same member");
}

#[test]
fn the_default_cooldown_is_a_day_and_zero_means_none() {
    let mut net = Net::new();
    let (owner, a) = rejected(&mut net, None);
    let c = owner.community.unwrap();
    net.advance(86_399_000);
    let mut again = same_key(&mut net, &a, "again");
    assert_eq!(
        code(&request(&mut net, &mut again, c, None)),
        "ADMISSION_CLOSED"
    );
    net.advance(1_000);
    let mut later = same_key(&mut net, &a, "later");
    ok(&request(&mut net, &mut later, c, None));

    let mut net = Net::new();
    let (owner, a) = rejected(&mut net, Some(0));
    let c = owner.community.unwrap();
    let mut again = same_key(&mut net, &a, "again");
    ok(&request(&mut net, &mut again, c, None));
}
