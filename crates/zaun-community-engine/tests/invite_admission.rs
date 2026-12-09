//! Invitations and admission: default roles, `pre_approved`, `admission_overrides` and the
//! approvers' view of a request (specification §8.6, §8.9; permissions §2.1, §4.7).
#![allow(clippy::unwrap_used, clippy::expect_used)]

use crate::admin_common;
use crate::support;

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

const MIN: u64 = 60_000;

/// The member's own state, as `{t}` text.
fn state_of(net: &mut Net, who: &mut Client) -> Value {
    let me = who.member;
    ok(&who.call(net, "member.get", None, json!({ "member_id": me })))["state"]["t"].clone()
}

/// The member's stored `probation_until`.
fn probation_until(net: &Net, who: &Client) -> Option<u64> {
    raw(net)
        .query_row(
            "SELECT probation_until FROM members WHERE member_id = ?1",
            [member_of(who).as_bytes()],
            |r| r.get::<_, Option<i64>>(0),
        )
        .unwrap()
        .map(|v| u64::try_from(v).unwrap())
}

/// Redeems `link` as a new client named `name`; returns it and its state.
fn join(net: &mut Net, c: CommunityId, link: &str, name: &str) -> (Client, Value) {
    let mut who = net.connect(name);
    let admitted = ok(&who.redeem(net, c, link, name));
    (who, admitted["state"]["t"].clone())
}

#[test]
fn an_invitation_requiring_approval_through_its_overrides_queues_the_member() {
    let mut net = Net::new();
    let mut f = community(&mut net, "OverApproval", 0);
    let c = f.genesis.community_id;
    let link = invite_with(
        &mut net,
        &mut f.owner,
        json!({ "admission_overrides": { "requires_approval": true } }),
    );
    let (_, state) = join(&mut net, c, &link, "queued");
    assert_eq!(state, "pending");
}

#[test]
fn an_approved_member_keeps_its_invitations_settings() {
    let mut net = Net::new();
    let mut f = community(&mut net, "OverApproved", 0);
    let c = f.genesis.community_id;
    let ch = Some(f.general);
    let overrides = json!({ "admission_overrides": { "requires_approval": true,
        "probation_period_s": 3_600, "newcomer_restrictions": bits(P::EMBED_LINKS) } });
    let link = invite_with(&mut net, &mut f.owner, overrides);
    let (mut who, state) = join(&mut net, c, &link, "approved");
    assert_eq!(state, "pending");
    // The invitation is gone by the time a moderator gets to the request.
    let id = raw(&net)
        .query_row(
            "SELECT invited_by_invite FROM members WHERE member_id = ?1",
            [member_of(&who).as_bytes()],
            |r| r.get::<_, Vec<u8>>(0),
        )
        .unwrap();
    raw(&net)
        .execute(
            "UPDATE invites SET admission_overrides = '{}' WHERE invite_id = ?1",
            [id],
        )
        .unwrap();
    net.advance(5 * MIN);
    let approved_at = net.clock_now();
    ok(&f.owner.call(
        &mut net,
        "membership.approve",
        None,
        json!({ "member_id": who.member }),
    ));
    assert_eq!(state_of(&mut net, &mut who), "probation");
    assert_eq!(probation_until(&net, &who), Some(approved_at + 60 * MIN));
    let link_text = json!({ "content": "see https://example.org" });
    let refused = who.call(&mut net, "message.send", ch, link_text);
    assert_eq!(code(&refused), "FORBIDDEN", "{refused}");
}

#[test]
fn an_invitations_stricter_probation_and_restrictions_bind_its_members() {
    let mut net = Net::new();
    let mut f = community(&mut net, "OverProbation", 0);
    let c = f.genesis.community_id;
    let ch = Some(f.general);
    let overrides = json!({ "admission_overrides": {
        "probation_period_s": 3_600, "probation_activity_min": 2,
        "newcomer_restrictions": bits(P::EMBED_LINKS) } });
    let link = invite_with(&mut net, &mut f.owner, overrides);
    let start = net.clock_now();
    let (mut who, state) = join(&mut net, c, &link, "newcomer");
    assert_eq!(state, "probation");
    assert_eq!(probation_until(&net, &who), Some(start + 60 * MIN));
    // The newcomer mask of the invitation applies, though the policy's is empty.
    let link_text = json!({ "content": "see https://example.org" });
    let refused = who.call(&mut net, "message.send", ch, link_text);
    assert_eq!(code(&refused), "FORBIDDEN", "{refused}");
    assert_eq!(refused["error"]["reason"], "probation");
    // A policy update applies to current probation timers, but never below the
    // invitation's period.
    ok(&f.owner.call(
        &mut net,
        "admission.policy.update",
        None,
        json!({ "probation_period_s": 60 }),
    ));
    assert_eq!(probation_until(&net, &who), Some(start + 60 * MIN));
    // The time alone, or one message, does not end it: the invitation asks for two.
    net.advance(61 * MIN);
    ok(&who.call(&mut net, "message.send", ch, json!({ "content": "one" })));
    net.advance(11 * MIN);
    assert_eq!(state_of(&mut net, &mut who), "probation");
    ok(&who.call(&mut net, "message.send", ch, json!({ "content": "two" })));
    net.advance(11 * MIN);
    assert_eq!(state_of(&mut net, &mut who), "active");
}

#[test]
fn an_invitations_waiting_period_holds_its_members_back() {
    let mut net = Net::new();
    let mut f = community(&mut net, "OverWaiting", 0);
    let c = f.genesis.community_id;
    let ch = Some(f.general);
    let link = invite_with(
        &mut net,
        &mut f.owner,
        json!({ "admission_overrides": { "waiting_period_s": 600 } }),
    );
    let (mut who, _) = join(&mut net, c, &link, "waiting");
    let early = who.call(&mut net, "message.send", ch, json!({ "content": "hi" }));
    assert_eq!(code(&early), "FORBIDDEN", "{early}");
    net.advance(11 * MIN);
    ok(&who.call(&mut net, "message.send", ch, json!({ "content": "hi" })));
}

#[test]
fn a_lockdowns_approval_wins_over_a_pre_approved_invitation() {
    let mut net = Net::new();
    let mut f = community(&mut net, "Lockdown", 0);
    let c = f.genesis.community_id;
    let link = invite_with(&mut net, &mut f.owner, json!({ "pre_approved": true }));
    let (_, state) = join(&mut net, c, &link, "before");
    assert_ne!(state, "pending");
    let body = json!({ "restrictions": [{ "t": "require_approval" }], "expires_in_s": 600 });
    ok(&f
        .owner
        .call(&mut net, "moderation.lockdown.enable", None, body));
    let (_, state) = join(&mut net, c, &link, "during");
    assert_eq!(state, "pending");
}

#[test]
fn a_pre_approved_invitation_counts_only_while_its_issuer_may_approve() {
    let mut net = Net::new();
    let mut f = community(&mut net, "Issuer", 1);
    let c = f.genesis.community_id;
    let m0 = member_of(&f.members[0]);
    let approver = seed_role(&net, c, Some(m0), P::APPROVE_MEMBERS | P::CREATE_INVITE, 1);
    let link = invite_with(&mut net, &mut f.members[0], json!({ "pre_approved": true }));
    // The policy requires approval; the issuer's pre-approval skips it.
    ok(&f.owner.call(
        &mut net,
        "admission.policy.update",
        None,
        json!({ "requires_approval": true }),
    ));
    let (_, state) = join(&mut net, c, &link, "approved");
    assert_ne!(state, "pending");
    // The issuer lost APPROVE_MEMBERS: its pre-approval no longer counts.
    raw(&net)
        .execute(
            "DELETE FROM member_roles WHERE community_id = ?1 AND role_id = ?2",
            rusqlite::params![c.as_bytes(), approver.as_bytes()],
        )
        .unwrap();
    let (_, state) = join(&mut net, c, &link, "unapproved");
    assert_eq!(state, "pending");
}

#[test]
fn overrides_may_not_lower_the_activity_minimum() {
    let mut net = Net::new();
    let mut f = community(&mut net, "Activity", 0);
    ok(&f.owner.call(
        &mut net,
        "admission.policy.update",
        None,
        json!({ "probation_activity_min": 3 }),
    ));
    let lower = json!({ "max_uses": 0, "expires_in_s": null,
        "admission_overrides": { "probation_activity_min": 1 } });
    let refused = f.owner.call(&mut net, "invite.create", None, lower);
    assert_eq!(code(&refused), "BAD_REQUEST");
    invite_with(
        &mut net,
        &mut f.owner,
        json!({ "admission_overrides": { "probation_activity_min": 3 } }),
    );
    // With `pre_approved`, an override requiring approval is the same conflict as
    // `requires_approval: true`.
    let both = json!({ "max_uses": 0, "expires_in_s": null, "pre_approved": true,
        "admission_overrides": { "requires_approval": true } });
    let conflict = f.owner.call(&mut net, "invite.create", None, both);
    assert_eq!(code(&conflict), "BAD_REQUEST");
}
