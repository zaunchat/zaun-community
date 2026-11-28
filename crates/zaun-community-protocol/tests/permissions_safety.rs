//! Admission policy management (permissions §3.3, §4.6; specification §8.9).
#![allow(clippy::unwrap_used, clippy::expect_used)]

#[path = "permissions_fixture.rs"]
mod fixture;

use fixture::*;
use zaun_community_protocol::bits::Permissions as P;
use zaun_community_protocol::model::MembershipState;
use zaun_community_protocol::permissions::safety::{
    admission_policy_update, validate_newcomer_restrictions,
};
use zaun_community_protocol::permissions::{Denial, Invalid, Refusal, Resolver, Subject, Top};

const E: P = P::empty();

#[test]
fn newcomer_mask_with_view_channel_is_rejected() {
    let bad = validate_newcomer_restrictions(E, P::VIEW_CHANNEL | P::EMBED_LINKS);
    assert_eq!(bad, Err(Invalid::NewcomerMaskHidesChannels));
    assert_eq!(validate_newcomer_restrictions(E, P::EMBED_LINKS), Ok(()));
    let err = admission_policy_update(&party(1, 3), P::EMBED_LINKS, E, P::ATTACH_FILES);
    assert_eq!(
        err,
        Err(Refusal::Forbidden(Denial::missing(P::ATTACH_FILES)))
    );
    assert_eq!(
        admission_policy_update(&owner_party(1), E, E, P::ATTACH_FILES),
        Ok(())
    );
}

#[test]
fn administrator_in_probation_cannot_lift_the_newcomer_mask() {
    let roles = [role(1, P::ADMINISTRATOR | P::MANAGE_SAFETY, 4)];
    let mut c = ctx(member_bits());
    c.newcomer_restrictions = P::EMBED_LINKS;
    let s = Subject {
        state: MembershipState::Probation,
        ..subject(2, &roles)
    };
    let r = Resolver::new(s, &c);
    let me = r.party();
    assert!(me.is_admin && !me.is_owner && me.top == Top::Position(4));
    let cp = r.community().effective;
    let err = admission_policy_update(&me, cp, P::EMBED_LINKS, E);
    assert_eq!(
        err,
        Err(Refusal::Forbidden(Denial::missing(P::EMBED_LINKS)))
    );
    // Unrelated bits it holds may still be added to the mask.
    assert_eq!(
        admission_policy_update(&me, cp, P::EMBED_LINKS, P::EMBED_LINKS | P::ATTACH_FILES),
        Ok(())
    );
}
