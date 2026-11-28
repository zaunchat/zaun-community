//! Lockdown management (permissions §4.6, specification §8.10): H3 against the permissions
//! before the lockdown step, and no swapping or lifting a higher moderator's lockdown.
#![allow(clippy::unwrap_used, clippy::expect_used)]

#[path = "permissions_fixture.rs"]
mod fixture;

use fixture::*;
use zaun_community_protocol::bits::Permissions as P;
use zaun_community_protocol::permissions::safety::{lockdown_disable, lockdown_enable};
use zaun_community_protocol::permissions::{
    ActiveLockdown, Denial, Invalid, Lockdown, LockdownRestrictions as LR, Refusal, Resolver,
    Subject, Top,
};

const E: P = P::empty();
const DAY: u64 = 86_400_000;

fn hierarchy() -> Refusal {
    Refusal::Forbidden(Denial::hierarchy())
}

fn active(top: u32, mask: P) -> ActiveLockdown {
    ActiveLockdown {
        enabled_by: Top::Position(top),
        mask,
    }
}

#[test]
fn lockdown_enable_checks_duration_and_mask() {
    let a = party(1, 3);
    let r = LR::DISABLE_ATTACHMENTS;
    assert_eq!(
        lockdown_enable(&a, P::ATTACH_FILES, r, E, 60_000, None),
        Ok(())
    );
    let short = lockdown_enable(&a, P::ATTACH_FILES, r, E, 59_999, None);
    assert_eq!(short, Err(Invalid::Duration.into()));
    assert!(lockdown_enable(&a, E, r, E, 60_000, None).is_err());
    // restrict_newcomers is checked against the policy's mask only.
    let n = LR::RESTRICT_NEWCOMERS;
    assert_eq!(
        lockdown_enable(&a, P::EMBED_LINKS, n, P::EMBED_LINKS, 60_000, None),
        Ok(())
    );
}

#[test]
fn moderator_can_renew_and_disable_their_own_lockdown() {
    let roles = [role(
        1,
        P::MANAGE_SAFETY | P::ATTACH_FILES | P::CREATE_INVITE,
        3,
    )];
    let r = LR::DISABLE_ATTACHMENTS | LR::DISABLE_INVITE_CREATE;
    let l = Lockdown {
        restrictions: r,
        expires_at_ms: NOW + DAY,
        newcomer_window_ms: 0,
    };
    let mut c = ctx(member_bits());
    c.lockdown = Some(&l);
    let res = Resolver::new(subject(2, &roles), &c);
    let (me, cp) = (res.party(), res.community());
    // The lockdown removed the bits from cp, but not from the pre-lockdown permissions.
    assert!(!cp.effective.intersects(P::ATTACH_FILES | P::CREATE_INVITE));
    assert!(
        cp.before_lockdown
            .contains(P::ATTACH_FILES | P::CREATE_INVITE)
    );
    let own = active(3, Lockdown::max_mask(r, E));
    let held = cp.before_lockdown;
    assert_eq!(lockdown_enable(&me, held, r, E, DAY, Some(own)), Ok(()));
    assert_eq!(lockdown_disable(&me, held, own), Ok(()));
    // Against the post-lockdown set the renewal would fail.
    assert!(lockdown_enable(&me, cp.effective, r, E, DAY, Some(own)).is_err());
}

#[test]
fn timeout_still_applies_to_lockdown_management() {
    let roles = [role(1, P::MANAGE_SAFETY | P::ATTACH_FILES, 3)];
    let s = Subject {
        timeout_until_ms: Some(NOW + 1),
        ..subject(2, &roles)
    };
    let held = Resolver::new(s, &ctx(member_bits()))
        .community()
        .before_lockdown;
    let own = active(3, P::ATTACH_FILES);
    assert!(lockdown_disable(&party(2, 3), held, own).is_err());
}

#[test]
fn admin_can_renew_a_lower_moderators_lockdown() {
    let r = LR::DISABLE_ATTACHMENTS;
    let l = Lockdown {
        restrictions: r,
        expires_at_ms: NOW + DAY,
        newcomer_window_ms: 0,
    };
    let mut c = ctx(member_bits());
    c.lockdown = Some(&l);
    let roles = [role(1, P::ADMINISTRATOR, 5)];
    let res = Resolver::new(subject(2, &roles), &c);
    let (admin, cp) = (res.party(), res.community());
    assert!(!cp.effective.contains(P::ATTACH_FILES));
    let lower = active(3, Lockdown::max_mask(r, E));
    assert_eq!(
        lockdown_enable(&admin, cp.before_lockdown, r, E, DAY, Some(lower)),
        Ok(())
    );
    assert_eq!(lockdown_disable(&admin, cp.before_lockdown, lower), Ok(()));
}

#[test]
fn replacing_a_higher_moderators_lockdown_is_refused() {
    let r = LR::DISABLE_ATTACHMENTS;
    let held = P::ATTACH_FILES;
    let higher = active(4, held);
    let replace = lockdown_enable(&party(1, 3), held, r, E, 60_000, Some(higher));
    assert_eq!(replace, Err(hierarchy()));
    assert_eq!(
        lockdown_enable(&party(1, 4), held, r, E, 60_000, Some(higher)),
        Ok(())
    );
    let owners = ActiveLockdown {
        enabled_by: Top::Owner,
        mask: held,
    };
    assert_eq!(
        lockdown_enable(&owner_party(1), E, r, E, 60_000, Some(owners)),
        Ok(())
    );
}

#[test]
fn lower_moderator_cannot_lift_higher_moderators_lockdown() {
    let held = P::ATTACH_FILES;
    assert_eq!(
        lockdown_disable(&party(1, 3), held, active(4, held)),
        Err(hierarchy())
    );
    assert_eq!(
        lockdown_disable(&party(1, 4), held, active(4, held)),
        Ok(())
    );
    let owners = ActiveLockdown {
        enabled_by: Top::Owner,
        mask: held,
    };
    assert_eq!(
        lockdown_disable(&party(1, 99), held, owners),
        Err(hierarchy())
    );
    assert_eq!(lockdown_disable(&owner_party(1), E, owners), Ok(()));
    // H3: lifting restrictions on bits one does not hold is refused.
    let err = lockdown_disable(&party(1, 4), E, active(4, held));
    assert_eq!(
        err,
        Err(Refusal::Forbidden(Denial::missing(P::ATTACH_FILES)))
    );
}
