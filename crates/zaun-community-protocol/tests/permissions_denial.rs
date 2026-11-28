//! Waiting period and denial attribution (specification §6.4, permissions §3.3, §6).
#![allow(clippy::unwrap_used, clippy::expect_used)]

#[path = "permissions_fixture.rs"]
mod fixture;

use fixture::*;
use zaun_community_protocol::bits::Permissions as P;
use zaun_community_protocol::error_code::ErrorCode;
use zaun_community_protocol::model::MembershipState;
use zaun_community_protocol::permissions::{DenialReason, Resolver, Subject};

#[test]
fn waiting_period_withholds_posting_with_reason_probation() {
    let mut c = ctx(member_bits());
    c.waiting_period_ms = 600_000;
    let fresh = Subject {
        admitted_at_ms: NOW - 1,
        ..subject(1, &[])
    };
    let r = Resolver::new(fresh, &c).channel(&text(&[]));
    assert!(r.waiting && !r.effective.intersects(P::SEND_MESSAGES | P::ADD_REACTIONS));
    assert_eq!(
        r.require(P::SEND_MESSAGES).unwrap_err().reason,
        Some(DenialReason::Probation)
    );
    assert!(chp(subject(1, &[]), &c, &text(&[])).contains(P::SEND_MESSAGES));
}

#[test]
fn a_never_granted_bit_has_no_reason_and_dependants_inherit_one() {
    let mut c = ctx(member_bits());
    c.newcomer_restrictions = P::SEND_MESSAGES;
    let s = Subject {
        state: MembershipState::Probation,
        ..subject(1, &[])
    };
    let r = Resolver::new(s, &c).channel(&text(&[]));
    assert_eq!(r.require(P::MANAGE_MESSAGES).unwrap_err().reason, None);
    assert_eq!(
        r.require(P::ATTACH_FILES).unwrap_err().reason,
        Some(DenialReason::Probation)
    );
    // Mixed: one restricted bit and one never granted → the restriction is not the cause.
    let d = r
        .require(P::SEND_MESSAGES | P::MANAGE_MESSAGES)
        .unwrap_err();
    assert_eq!(d.reason, None);
    assert_eq!(d.error_code(), ErrorCode::Forbidden);
}
