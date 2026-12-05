//! Invitations and admission: default roles, `pre_approved`, `admission_overrides` and the
//! approvers' view of a request (specification §8.6, §8.9; permissions §2.1, §4.7).
#![allow(clippy::unwrap_used, clippy::expect_used)]

mod admin_common;
mod support;

use admin_common::*;
use serde_json::{Value, json};
use support::*;
use zaun_community_protocol::bits::Permissions as P;
use zaun_community_protocol::ids::{CommunityId, MemberId, RoleId};

/// Marks `role` as a bot's managed role (permissions §2.1).
fn make_managed(net: &Net, c: CommunityId, role: RoleId) {
    raw(net)
        .execute(
            "UPDATE roles SET managed_by = ?3 WHERE community_id = ?1 AND role_id = ?2",
            rusqlite::params![c.as_bytes(), role.as_bytes(), [7u8; 16]],
        )
        .unwrap();
}

/// The role ids `m` holds.
fn roles_of(net: &Net, c: CommunityId, m: MemberId) -> Vec<RoleId> {
    zaun_community_engine::repo::member_roles::list(&raw(net), c, m).unwrap()
}

/// Creates an invitation with `extra` fields; returns its secret.
fn invite_with(net: &mut Net, by: &mut Client, extra: Value) -> String {
    let mut body = json!({ "max_uses": 0, "expires_in_s": null });
    body.as_object_mut()
        .unwrap()
        .extend(extra.as_object().unwrap().clone());
    let created = ok(&by.call(net, "invite.create", None, body));
    secret_of(created["link"].as_str().unwrap())
}

#[test]
fn a_managed_role_is_never_an_invitation_default() {
    let mut net = Net::new();
    let mut f = community(&mut net, "Managed", 0);
    let c = f.genesis.community_id;
    let managed = seed_role(&net, c, None, P::SEND_MESSAGES, 1);
    make_managed(&net, c, managed);
    let refused = f.owner.call(
        &mut net,
        "invite.create",
        None,
        json!({ "max_uses": 0, "expires_in_s": null, "default_role_ids": [managed] }),
    );
    assert_eq!(code(&refused), "CONFLICT");
    // A role that became managed after the invitation was made is dropped at redemption.
    let later = seed_role(&net, c, None, P::SEND_MESSAGES, 2);
    let plain = seed_role(&net, c, None, P::SEND_MESSAGES, 3);
    let link = invite_with(
        &mut net,
        &mut f.owner,
        json!({ "default_role_ids": [later, plain] }),
    );
    make_managed(&net, c, later);
    let mut joiner = net.connect("joiner");
    ok(&joiner.redeem(&mut net, c, &link, "joiner"));
    assert_eq!(roles_of(&net, c, member_of(&joiner)), vec![plain]);
}

#[test]
fn approvers_see_an_invited_request_with_its_state_and_admission() {
    let mut net = Net::new();
    let mut f = community(&mut net, "Queue", 0);
    let c = f.genesis.community_id;
    let link = invite_with(&mut net, &mut f.owner, json!({ "requires_approval": true }));
    let mut joiner = net.connect("joiner");
    let admitted = ok(&joiner.redeem(&mut net, c, &link, "joiner"));
    assert_eq!(admitted["state"]["t"], "pending");
    f.owner.pull(&mut net);
    let requested = f.owner.events_of("membership.requested");
    assert_eq!(requested.len(), 1);
    let body = &requested[0]["body"];
    assert_eq!(body["state"]["t"], "pending");
    assert_eq!(body["admission"]["via"], "invite");
    assert!(body["admission"]["invite_id"].is_string());
}

#[test]
fn a_withdrawn_request_is_told_only_to_approvers() {
    let mut net = Net::new();
    let mut f = community(&mut net, "Withdraw", 1);
    let c = f.genesis.community_id;
    let link = invite_with(&mut net, &mut f.owner, json!({ "requires_approval": true }));
    let mut joiner = net.connect("joiner");
    ok(&joiner.redeem(&mut net, c, &link, "joiner"));
    let who = member_of(&joiner);
    f.members[0].pull(&mut net);
    f.owner.pull(&mut net);
    let before = f.members[0].events.len();
    ok(&joiner.call(&mut net, "community.leave", None, json!({})));
    f.members[0].pull(&mut net);
    f.owner.pull(&mut net);
    // A member who never saw the request never hears of its withdrawal (§11).
    let heard: Vec<_> = f.members[0].events[before..]
        .iter()
        .filter(|e| e.to_string().contains(json!(who).as_str().unwrap()))
        .collect();
    assert!(heard.is_empty(), "{heard:?}");
    assert!(f.owner.events_of("member.left").is_empty());
    let updated = f.owner.events_of("membership.updated");
    assert_eq!(updated.len(), 1);
    assert_eq!(updated[0]["body"]["member_id"], json!(who));
    assert_eq!(updated[0]["body"]["state"]["t"], "left");
    // The approval queue no longer lists it.
    let queued: i64 = raw(&net)
        .query_row("SELECT count(*) FROM membership_requests", [], |r| r.get(0))
        .unwrap();
    assert_eq!(queued, 0);
}
