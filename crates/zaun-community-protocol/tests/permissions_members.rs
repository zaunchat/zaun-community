//! Member and membership hierarchy checks (permissions §4.1, §4.3, §4.5, §4.6).
#![allow(clippy::unwrap_used, clippy::expect_used)]

#[path = "permissions_fixture.rs"]
mod fixture;

use fixture::*;
use zaun_community_protocol::bits::Permissions as P;
use zaun_community_protocol::model::MembershipState as S;
use zaun_community_protocol::permissions::{
    ALL, ConflictReason, Denial, Grant, Invalid, Party, Refusal, members,
};

fn hierarchy() -> Refusal {
    Refusal::Forbidden(Denial::hierarchy())
}

fn admin(n: u8, top: u32) -> Party {
    Party {
        is_admin: true,
        ..party(n, top)
    }
}

#[test]
fn admin_cannot_kick_member_with_equal_top_role() {
    assert_eq!(
        members::kick_or_ban(&admin(1, 5), &party(2, 5)),
        Err(hierarchy())
    );
    assert_eq!(members::kick_or_ban(&party(1, 6), &party(2, 5)), Ok(()));
}

#[test]
fn nobody_but_the_owner_acts_on_the_owner() {
    let o = owner_party(9);
    assert_eq!(members::kick_or_ban(&admin(1, 99), &o), Err(hierarchy()));
    assert_eq!(members::nickname(&party(1, 99), &o), Err(hierarchy()));
    assert_eq!(
        members::moderate_content(&admin(1, 99), &o),
        Err(hierarchy())
    );
    assert_eq!(members::nickname(&o, &o), Ok(()));
    assert_eq!(members::timeout(&o, &o, false, None, NOW), Err(hierarchy()));
}

#[test]
fn kick_and_ban_refuse_self() {
    let me = party(1, 5);
    assert!(matches!(
        members::kick_or_ban(&me, &me),
        Err(Refusal::Forbidden(_))
    ));
}

#[test]
fn timeout_refuses_administrators_and_long_durations() {
    let (a, t) = (party(1, 5), party(2, 1));
    assert!(members::timeout(&a, &t, true, Some(NOW + 1), NOW).is_err());
    let max = 28 * 24 * 3_600_000;
    assert_eq!(
        members::timeout(&a, &t, false, Some(NOW + max), NOW),
        Ok(())
    );
    let too_long = members::timeout(&a, &t, false, Some(NOW + max + 1), NOW);
    assert_eq!(too_long, Err(Refusal::BadRequest(Invalid::Duration)));
}

#[test]
fn message_deletion_has_no_h2() {
    assert_eq!(
        members::moderate_content(&party(1, 1), &party(2, 50)),
        Ok(())
    );
}

#[test]
fn membership_transitions_check_state_and_hierarchy() {
    let (a, t) = (party(1, 5), party(2, 1));
    let wrong = Err(Refusal::Conflict(ConflictReason::WrongState));
    let admitted = Err(Refusal::Conflict(ConflictReason::AlreadyMember));
    assert_eq!(members::suspend(&a, &t, S::Active), Ok(()));
    assert_eq!(members::suspend(&a, &t, S::Pending), wrong);
    assert_eq!(members::restore(&a, &t, S::Suspended), Ok(()));
    assert_eq!(
        members::suspend(&party(1, 1), &t, S::Active),
        Err(hierarchy())
    );
    assert_eq!(members::reject(S::Probation), admitted);
    // Ending probation early needs H2; approving a pending member needs the default roles.
    assert_eq!(
        members::approve(&party(1, 1), ALL, &t, S::Probation, &[]),
        Err(hierarchy())
    );
    let high = [Grant::from(role(4, P::empty(), 9))];
    assert_eq!(
        members::approve(&a, ALL, &t, S::Pending, &high),
        Err(hierarchy())
    );
    assert_eq!(members::approve(&a, ALL, &t, S::Pending, &[]), Ok(()));
    // Approval needs hierarchy over the default roles, not MANAGE_ROLES.
    let low = [Grant::from(role(4, P::KICK_MEMBERS, 2))];
    let cp = P::APPROVE_MEMBERS | P::KICK_MEMBERS;
    assert_eq!(members::approve(&a, cp, &t, S::Pending, &low), Ok(()));
    let err = members::approve(&a, P::APPROVE_MEMBERS, &t, S::Pending, &low);
    assert_eq!(
        err,
        Err(Refusal::Forbidden(Denial::missing(P::KICK_MEMBERS)))
    );
    let already = members::approve(&a, ALL, &t, S::Active, &[]);
    assert_eq!(
        already,
        Err(Refusal::Conflict(ConflictReason::AlreadyMember))
    );
    assert_eq!(ConflictReason::AlreadyMember.wire(), Some("already_member"));
}
