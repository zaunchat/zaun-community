//! Step 7 restrictions, the membership-state result and denial attribution (§3.0, §3.3).
#![allow(clippy::unwrap_used, clippy::expect_used)]

use crate::permissions_fixture as fixture;

use fixture::*;
use zaun_community_protocol::bits::Permissions as P;
use zaun_community_protocol::error_code::ErrorCode;
use zaun_community_protocol::model::{ChannelKind, MembershipState};
use zaun_community_protocol::permissions::{
    ALL, DenialReason, LOCK_MASK, Lockdown, LockdownRestrictions as LR, Resolver, Subject,
    TIMEOUT_KEEP, all_in,
};

const MOD: P = P::KICK_MEMBERS.union(P::MANAGE_MESSAGES);

fn lockdown(r: LR) -> Lockdown {
    Lockdown {
        restrictions: r,
        expires_at_ms: NOW + 1,
        newcomer_window_ms: 1000,
    }
}

#[test]
fn timed_out_member_keeps_only_view_and_history() {
    let roles = [role(1, MOD, 1)];
    let s = Subject {
        timeout_until_ms: Some(NOW + 1),
        ..subject(2, &roles)
    };
    let c = ctx(member_bits());
    assert_eq!(chp(s, &c, &text(&[])), TIMEOUT_KEEP);
    let expired = Subject {
        timeout_until_ms: Some(NOW),
        ..s
    };
    assert!(chp(expired, &c, &text(&[])).contains(P::SEND_MESSAGES));
}

#[test]
fn timed_out_moderator_cannot_kick() {
    let roles = [role(1, MOD, 1)];
    let s = Subject {
        timeout_until_ms: Some(NOW + 1),
        ..subject(2, &roles)
    };
    let r = Resolver::new(s, &ctx(member_bits())).community();
    let d = r.require(P::KICK_MEMBERS).unwrap_err();
    assert_eq!(d.reason, Some(DenialReason::Timeout));
    assert_eq!(d.error_code(), ErrorCode::TimedOut);
}

#[test]
fn administrator_cannot_be_timed_out() {
    let roles = [role(1, P::ADMINISTRATOR, 1)];
    let s = Subject {
        timeout_until_ms: Some(NOW + 1),
        ..subject(2, &roles)
    };
    assert_eq!(cp(s, &ctx(P::empty())), ALL - P::MANAGE_BOTS);
}

#[test]
fn pending_member_holds_no_permissions_despite_roles() {
    let roles = [role(1, P::ADMINISTRATOR, 1)];
    for state in [
        MembershipState::Pending,
        MembershipState::Suspended,
        MembershipState::Banned,
    ] {
        let s = Subject {
            state,
            ..subject(2, &roles)
        };
        assert_eq!(cp(s, &ctx(ALL)), P::empty());
        assert_eq!(chp(s, &ctx(ALL), &text(&[])), P::empty());
    }
}

#[test]
fn probation_mask_binds_administrators_but_not_the_owner() {
    let mut c = ctx(member_bits());
    c.newcomer_restrictions = P::EMBED_LINKS | P::MENTION_EVERYONE;
    let roles = [role(1, P::ADMINISTRATOR, 1)];
    let s = Subject {
        state: MembershipState::Probation,
        ..subject(2, &roles)
    };
    let r = Resolver::new(s, &c).channel(&text(&[]));
    assert!(!r.effective.intersects(c.newcomer_restrictions));
    let d = r.require(P::VIEW_CHANNEL | P::EMBED_LINKS).unwrap_err();
    assert_eq!(
        (d.missing, d.reason),
        (P::EMBED_LINKS, Some(DenialReason::Probation))
    );
    assert_eq!(d.reason.unwrap().wire(), Some("probation"));
    assert_eq!(chp(owner(9), &c, &text(&[])), all_in(ChannelKind::Text));
}

#[test]
fn lockdown_restricts_administrator_but_not_owner() {
    let l = lockdown(LR::DISABLE_ATTACHMENTS | LR::DISABLE_INVITE_CREATE);
    let mut c = ctx(member_bits());
    c.lockdown = Some(&l);
    let roles = [role(1, P::ADMINISTRATOR, 1)];
    let r = Resolver::new(subject(2, &roles), &c).channel(&text(&[]));
    assert!(!r.effective.intersects(P::ATTACH_FILES | P::CREATE_INVITE));
    assert_eq!(
        r.require(P::ATTACH_FILES).unwrap_err().reason,
        Some(DenialReason::Lockdown)
    );
    assert_eq!(chp(owner(9), &c, &text(&[])), all_in(ChannelKind::Text));
    c.now_ms = NOW + 1; // expired
    assert!(chp(subject(2, &roles), &c, &text(&[])).contains(P::ATTACH_FILES));
}

#[test]
fn restrict_newcomers_hits_only_recently_admitted_members() {
    let l = lockdown(LR::RESTRICT_NEWCOMERS);
    let mut c = ctx(member_bits() | P::MENTION_EVERYONE);
    c.lockdown = Some(&l);
    c.newcomer_restrictions = P::EMBED_LINKS | P::MENTION_EVERYONE;
    let recent = Subject {
        admitted_at_ms: NOW - 10,
        ..subject(1, &[])
    };
    assert!(!chp(recent, &c, &text(&[])).intersects(P::EMBED_LINKS | P::MENTION_EVERYONE));
    assert!(chp(subject(1, &[]), &c, &text(&[])).contains(P::EMBED_LINKS));
}

#[test]
fn locked_channel_removes_lock_mask_except_for_channel_managers_and_admins() {
    let mut ch = text(&[]);
    ch.locked = true;
    let c = ctx(member_bits());
    let r = Resolver::new(subject(1, &[]), &c).channel(&ch);
    assert!(!r.effective.intersects(LOCK_MASK));
    let d = r.require(P::SEND_MESSAGES).unwrap_err();
    assert_eq!(d.reason, Some(DenialReason::ChannelLocked));
    assert_eq!(d.reason.unwrap().wire(), Some("lockdown"));
    let managers = [role(1, P::MANAGE_CHANNELS, 1)];
    assert!(chp(subject(2, &managers), &c, &ch).contains(P::SEND_MESSAGES));
    let admins = [role(1, P::ADMINISTRATOR, 1)];
    assert!(chp(subject(2, &admins), &c, &ch).contains(P::SEND_MESSAGES));
}
