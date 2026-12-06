//! Invitations without escalation (permissions §4.7, specification §8.6).
#![allow(clippy::unwrap_used, clippy::expect_used)]

#[path = "permissions_fixture.rs"]
mod fixture;

use fixture::*;
use zaun_community_protocol::bits::Permissions as P;
use zaun_community_protocol::model::MembershipState as S;
use zaun_community_protocol::permissions::invites::{
    InviteCreation, InviteRequest, invite_create, redeemable_roles,
};
use zaun_community_protocol::permissions::{ALL, Denial, DenialReason, Grant, Invalid, Refusal};

const E: P = P::empty();

fn hierarchy() -> Refusal {
    Refusal::Forbidden(Denial::hierarchy())
}

fn request<'a>(rule: InviteCreation, roles: &'a [Grant<'a>]) -> InviteRequest<'a> {
    InviteRequest {
        rule,
        default_roles: roles,
        requires_approval: false,
        pre_approved: false,
        overrides_stricter: true,
    }
}

#[test]
fn invite_creation_rules() {
    let a = party(1, 5);
    let cp = P::CREATE_INVITE;
    assert_eq!(
        invite_create(
            &a,
            S::Probation,
            cp,
            &request(InviteCreation::Permission, &[])
        ),
        Ok(())
    );
    let err =
        invite_create(&a, S::Probation, cp, &request(InviteCreation::Active, &[])).unwrap_err();
    assert!(matches!(
        err,
        Refusal::Forbidden(Denial {
            reason: Some(DenialReason::Probation),
            ..
        })
    ));
    let err = invite_create(&a, S::Active, cp, &request(InviteCreation::Moderators, &[]));
    assert_eq!(
        err,
        Err(Refusal::Forbidden(Denial::missing(P::MANAGE_INVITES)))
    );
    let mut req = request(InviteCreation::Permission, &[]);
    req.pre_approved = true;
    let err = invite_create(&a, S::Active, cp, &req);
    assert_eq!(
        err,
        Err(Refusal::Forbidden(Denial::missing(P::APPROVE_MEMBERS)))
    );
    req.requires_approval = true;
    assert_eq!(
        invite_create(&a, S::Active, ALL, &req),
        Err(Invalid::PreApprovedWithApproval.into())
    );
    let mut looser = request(InviteCreation::Permission, &[]);
    looser.overrides_stricter = false;
    assert_eq!(
        invite_create(&a, S::Active, ALL, &looser),
        Err(Invalid::LooserAdmission.into())
    );
}

#[test]
fn invite_cannot_grant_role_above_issuer() {
    let high = [Grant::from(role(4, E, 5))];
    let r = invite_create(
        &party(1, 5),
        S::Active,
        ALL,
        &request(InviteCreation::Permission, &high),
    );
    assert_eq!(r, Err(hierarchy()));
}

#[test]
fn invite_default_role_above_issuer_is_dropped_at_redemption() {
    let roles = [
        role(2, P::KICK_MEMBERS, 2),
        role(3, E, 7),
        role(4, P::BAN_MEMBERS, 1),
    ]
    .map(Grant::from);
    let issuer = party(1, 5);
    let cp = P::MANAGE_ROLES | P::KICK_MEMBERS;
    let kept: Vec<_> = redeemable_roles(&issuer, cp, &roles).collect();
    assert_eq!(kept, vec![rid(2)]);
    assert_eq!(redeemable_roles(&issuer, E, &roles).count(), 0);
}
