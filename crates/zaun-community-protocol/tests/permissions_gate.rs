//! The membership state gate (§3.0, specification §6.4) and `Requirement::check`.
#![allow(clippy::unwrap_used, clippy::expect_used)]

#[path = "permissions_fixture.rs"]
mod fixture;

use fixture::*;
use zaun_community_protocol::bits::Permissions as P;
use zaun_community_protocol::error_code::ErrorCode;
use zaun_community_protocol::model::MembershipState as S;
use zaun_community_protocol::permissions::{
    Access, DenialReason, GateDenial, PENDING_ALLOWED, Resolver, Subject, TABLE, gate,
    gate_unbound, required,
};

#[test]
fn pending_member_may_only_read_the_summary_and_leave() {
    for cmd in PENDING_ALLOWED {
        assert_eq!(gate(S::Pending, cmd), Ok(()), "{cmd}");
    }
    let refused = ["message.send", "member.list", "sync.snapshot"];
    for cmd in refused {
        let err = gate(S::Pending, cmd).unwrap_err();
        assert_eq!(err.error_code(), ErrorCode::PendingApproval);
    }
}

#[test]
fn suspended_member_gets_the_pending_allow_list_and_suspended() {
    assert_eq!(gate(S::Suspended, "community.leave"), Ok(()));
    assert_eq!(gate(S::Suspended, "sync.ack"), Ok(()));
    assert_eq!(gate(S::Suspended, "community.rotations"), Ok(()));
    assert_eq!(gate(S::Pending, "community.rotations"), Ok(()));
    let err = gate(S::Suspended, "message.send").unwrap_err();
    assert_eq!(err, GateDenial::Suspended);
    assert_eq!(err.error_code(), ErrorCode::Suspended);
}

#[test]
fn banned_and_left_members_issue_nothing() {
    assert_eq!(gate(S::Banned, "community.get"), Err(GateDenial::Banned));
    assert_eq!(gate(S::Left, "community.get"), Err(GateDenial::NotBound));
}

#[test]
fn admitted_members_pass_the_gate_but_not_unbound_commands() {
    for state in [S::Probation, S::Active] {
        assert_eq!(gate(state, "member.ban"), Ok(()));
        let err = gate(state, "invite.redeem").unwrap_err();
        assert_eq!(err.error_code(), ErrorCode::Conflict);
    }
    assert_eq!(
        gate(S::Pending, "membership.request"),
        Err(GateDenial::AlreadyBound)
    );
}

#[test]
fn unbound_connections_accept_only_admission_commands() {
    assert_eq!(gate_unbound("invite.redeem"), Ok(()));
    assert_eq!(gate_unbound("session.hello"), Ok(()));
    assert_eq!(
        gate_unbound("community.get").unwrap_err().error_code(),
        ErrorCode::NotBound
    );
}

#[test]
fn bound_access_rows_are_exactly_the_pending_allow_list() {
    for (name, r) in TABLE.iter().filter(|(_, r)| !r.reserved) {
        let listed = PENDING_ALLOWED.contains(name);
        let open = matches!(r.access, Access::Bound | Access::Any);
        assert_eq!(listed, open, "{name}");
    }
}

#[test]
fn deleting_others_messages_needs_manage_messages() {
    let c = ctx(member_bits());
    let r = Resolver::new(subject(1, &[]), &c).channel(&text(&[]));
    let req = required("message.delete").unwrap();
    assert_eq!(req.check(&r, false, P::empty()), Ok(()));
    let d = req.check(&r, true, P::empty()).unwrap_err();
    assert_eq!(d.missing, P::MANAGE_MESSAGES);
}

#[test]
fn conditional_bits_apply_only_when_the_body_needs_them() {
    let c = ctx(member_bits() - P::ATTACH_FILES);
    let r = Resolver::new(subject(1, &[]), &c).channel(&text(&[]));
    let req = required("message.send").unwrap();
    assert_eq!(req.check(&r, false, P::empty()), Ok(()));
    let d = req.check(&r, false, P::ATTACH_FILES).unwrap_err();
    assert_eq!(d.missing, P::ATTACH_FILES);
    // A bit the row does not list as conditional is ignored.
    assert_eq!(req.check(&r, false, P::MANAGE_SAFETY), Ok(()));
}

#[test]
fn timed_out_member_cannot_react_even_with_an_existing_emoji() {
    let c = ctx(member_bits());
    let s = Subject {
        timeout_until_ms: Some(NOW + 1),
        ..subject(1, &[])
    };
    let r = Resolver::new(s, &c).channel(&text(&[]));
    let d = required("reaction.add")
        .unwrap()
        .check(&r, false, P::empty())
        .unwrap_err();
    assert_eq!(d.error_code(), ErrorCode::TimedOut);
    let d = required("message.edit")
        .unwrap()
        .check(&r, false, P::empty())
        .unwrap_err();
    assert_eq!(d.reason, Some(DenialReason::Timeout));
    assert!(
        required("message.history")
            .unwrap()
            .check(&r, false, P::empty())
            .is_ok()
    );
}

#[test]
fn waiting_period_blocks_reactions_with_reason_probation() {
    let mut c = ctx(member_bits());
    c.waiting_period_ms = 1_000;
    let s = Subject {
        admitted_at_ms: NOW,
        ..subject(1, &[])
    };
    let r = Resolver::new(s, &c).channel(&text(&[]));
    let d = required("reaction.add")
        .unwrap()
        .check(&r, false, P::empty())
        .unwrap_err();
    assert_eq!(d.reason, Some(DenialReason::Probation));
}

#[test]
fn the_reporter_reads_their_own_report_only() {
    let c = ctx(member_bits());
    let r = Resolver::new(subject(1, &[]), &c).community();
    let req = required("report.get").unwrap();
    assert!(req.check(&r, false, P::empty()).is_ok());
    assert_eq!(
        req.check(&r, true, P::empty()).unwrap_err().missing,
        P::MANAGE_REPORTS
    );
}
