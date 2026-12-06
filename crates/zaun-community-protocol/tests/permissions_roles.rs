//! Role management hierarchy checks (permissions §4.1, §4.2).
#![allow(clippy::unwrap_used, clippy::expect_used)]

#[path = "permissions_fixture.rs"]
mod fixture;

use fixture::*;
use zaun_community_protocol::bits::Permissions as P;
use zaun_community_protocol::ids::RoleId;
use zaun_community_protocol::permissions::{ALL, Denial, Invalid, Refusal, Role, roles};

fn hierarchy() -> Refusal {
    Refusal::Forbidden(Denial::hierarchy())
}

#[test]
fn assigning_lower_role_with_unheld_bits_is_rejected() {
    let (a, me) = (party(1, 5), party(1, 5));
    let low = role(3, P::BAN_MEMBERS, 2);
    let cp = P::MANAGE_ROLES | P::KICK_MEMBERS;
    let err = roles::member_role_change(&a, cp, &me, &low.into(), true).unwrap_err();
    assert_eq!(err, Refusal::Forbidden(Denial::missing(P::BAN_MEMBERS)));
    // Removal does not need it; the owner is exempt.
    assert_eq!(
        roles::member_role_change(&a, cp, &me, &low.into(), false),
        Ok(())
    );
    assert_eq!(
        roles::member_role_change(&owner_party(9), P::empty(), &me, &low.into(), true),
        Ok(())
    );
}

#[test]
fn role_at_or_above_the_actor_cannot_be_managed() {
    let a = party(1, 5);
    let same = role(3, P::empty(), 5);
    assert_eq!(
        roles::role_update(&a, ALL, &same, P::empty(), true),
        Err(hierarchy())
    );
    assert_eq!(roles::role_delete(&a, &same), Err(hierarchy()));
    assert_eq!(roles::role_delete(&owner_party(9), &same), Ok(()));
}

#[test]
fn roleless_member_cannot_edit_everyone() {
    let everyone = Role {
        id: RoleId::EVERYONE,
        permissions: P::empty(),
        position: 0,
    };
    let new = P::VIEW_CHANNEL;
    assert_eq!(
        roles::role_update(&party(1, 0), ALL, &everyone, new, false),
        Err(hierarchy())
    );
    assert_eq!(
        roles::role_update(&party(1, 1), ALL, &everyone, new, false),
        Ok(())
    );
    let other_fields = roles::role_update(&party(1, 1), ALL, &everyone, new, true);
    assert_eq!(other_fields, Err(Refusal::BadRequest(Invalid::Everyone)));
    assert_eq!(
        roles::role_delete(&owner_party(9), &everyone),
        Err(Refusal::BadRequest(Invalid::Everyone))
    );
}

#[test]
fn role_update_checks_changed_bits_and_unknown_bits() {
    let a = party(1, 5);
    let r = role(3, P::KICK_MEMBERS | P::from_bits_retain(1 << 62), 2);
    let cp = P::MANAGE_ROLES | P::SEND_MESSAGES;
    // Untouched bits the actor lacks pass through; unknown bits are preserved.
    assert_eq!(
        roles::role_update(&a, cp, &r, r.permissions | P::SEND_MESSAGES, false),
        Ok(())
    );
    let err = roles::role_update(&a, cp, &r, r.permissions - P::KICK_MEMBERS, false);
    assert_eq!(
        err,
        Err(Refusal::Forbidden(Denial::missing(P::KICK_MEMBERS)))
    );
    let unknown = roles::role_update(
        &a,
        ALL,
        &r,
        r.permissions | P::from_bits_retain(1 << 61),
        false,
    );
    assert_eq!(unknown, Err(Refusal::BadRequest(Invalid::SetsUnknownBits)));
}

#[test]
fn role_create_is_placed_below_the_actor_and_checks_h3() {
    assert_eq!(
        roles::role_create(&party(1, 4), P::KICK_MEMBERS, P::KICK_MEMBERS, 9),
        Ok(4)
    );
    assert_eq!(
        roles::role_create(&owner_party(1), P::empty(), ALL, 9),
        Ok(10)
    );
    assert_eq!(
        roles::role_create(&party(1, 0), ALL, P::empty(), 9),
        Err(hierarchy())
    );
    let err = roles::role_create(&party(1, 4), P::empty(), P::BAN_MEMBERS, 9).unwrap_err();
    assert_eq!(err, Refusal::Forbidden(Denial::missing(P::BAN_MEMBERS)));
}

#[test]
fn role_reorder_keeps_moves_below_the_actor_and_positions_unique() {
    let table = [
        role(1, P::empty(), 1),
        role(2, P::empty(), 2),
        role(3, P::empty(), 3),
    ];
    let a = party(9, 3);
    assert_eq!(
        roles::role_reorder(&a, &table, &[(rid(1), 2), (rid(2), 1)]),
        Ok(())
    );
    assert_eq!(
        roles::role_reorder(&a, &table, &[(rid(1), 4)]),
        Err(hierarchy())
    );
    assert_eq!(
        roles::role_reorder(&a, &table, &[(rid(3), 1), (rid(1), 3)]),
        Err(hierarchy())
    );
    let dup = roles::role_reorder(&a, &table, &[(rid(1), 2)]);
    assert_eq!(dup, Err(Refusal::BadRequest(Invalid::BadPosition)));
    let every = roles::role_reorder(&owner_party(8), &table, &[(RoleId::EVERYONE, 4)]);
    assert_eq!(every, Err(Refusal::BadRequest(Invalid::Everyone)));
    assert_eq!(
        roles::role_reorder(&owner_party(8), &table, &[(rid(3), 7)]),
        Ok(())
    );
    assert_eq!(
        roles::role_reorder(&a, &table, &[(rid(7), 1)]),
        Err(Refusal::NotFound)
    );
}
