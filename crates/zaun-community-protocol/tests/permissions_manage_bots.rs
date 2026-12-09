//! `MANAGE_BOTS` is granted and taken away only by the owner, on every path that hands a role
//! out, administrators included (permissions §4.1 H6).
#![allow(clippy::unwrap_used, clippy::expect_used)]

use crate::permissions_fixture as fixture;

use fixture::*;
use zaun_community_protocol::bits::Permissions as P;
use zaun_community_protocol::command::object::Capabilities;
use zaun_community_protocol::permissions::{ALL, Denial, Grant, Party, Refusal, roles};

const E: P = P::empty();

fn hierarchy() -> Refusal {
    Refusal::Forbidden(Denial::hierarchy())
}

/// A manager holding every bit, `MANAGE_BOTS` and `MANAGE_ROLES` included.
fn manager() -> Party {
    party(1, 5)
}

fn admin() -> Party {
    let mut p = party(2, 5);
    p.is_admin = true;
    p
}

#[test]
fn only_the_owner_puts_manage_bots_on_a_role() {
    let r = role(3, E, 2);
    for actor in [manager(), admin()] {
        assert_eq!(
            roles::role_update(&actor, ALL, &r, P::MANAGE_BOTS, false),
            Err(hierarchy())
        );
        assert_eq!(
            roles::role_create(&actor, ALL, P::MANAGE_BOTS, 5),
            Err(hierarchy())
        );
    }
    assert!(roles::role_update(&owner_party(9), E, &r, P::MANAGE_BOTS, false).is_ok());
    assert!(roles::role_create(&owner_party(9), E, P::MANAGE_BOTS, 5).is_ok());
    // @everyone too.
    let everyone = role(0, P::VIEW_CHANNEL, 0);
    let with = P::VIEW_CHANNEL | P::MANAGE_BOTS;
    assert_eq!(
        roles::role_update(&admin(), ALL, &everyone, with, false),
        Err(hierarchy())
    );
}

#[test]
fn only_the_owner_takes_it_away_but_others_edit_the_other_bits() {
    let r = role(3, P::MANAGE_BOTS, 2);
    for actor in [manager(), admin()] {
        assert_eq!(
            roles::role_update(&actor, ALL, &r, E, false),
            Err(hierarchy())
        );
        // Deleting the role takes it away too.
        assert_eq!(roles::role_delete(&actor, &r), Err(hierarchy()));
        let more = P::MANAGE_BOTS | P::SEND_MESSAGES;
        assert!(roles::role_update(&actor, ALL, &r, more, false).is_ok());
    }
    assert!(roles::role_update(&owner_party(9), E, &r, E, false).is_ok());
    assert!(roles::role_delete(&owner_party(9), &r).is_ok());
    // A role without it is deleted as before.
    assert!(roles::role_delete(&manager(), &role(4, P::SEND_MESSAGES, 2)).is_ok());
}

#[test]
fn only_the_owner_assigns_a_role_that_manages_bots() {
    let target = party(7, 1);
    let grant: Grant<'_> = role(3, P::MANAGE_BOTS, 2).into();
    for actor in [manager(), admin()] {
        assert_eq!(
            roles::member_role_change(&actor, ALL, &target, &grant, true),
            Err(hierarchy())
        );
        // Invitation default roles and approval use the same check.
        assert_eq!(
            roles::can_assign(&actor, ALL, &grant),
            Err(Denial::hierarchy())
        );
        assert_eq!(
            roles::can_grant(&actor, ALL, &grant),
            Err(Denial::hierarchy())
        );
        // Removing the role from a member below is not a grant.
        assert!(roles::member_role_change(&actor, ALL, &target, &grant, false).is_ok());
    }
    let owner = owner_party(9);
    assert!(roles::member_role_change(&owner, E, &target, &grant, true).is_ok());
    assert!(roles::can_assign(&owner, E, &grant).is_ok());
}

#[test]
fn the_hierarchy_still_binds_the_owner_granted_path() {
    // H4 comes first: a role at or above the actor stays out of reach whatever it holds.
    let high = role(3, E, 5);
    assert_eq!(
        roles::role_update(&manager(), ALL, &high, P::SEND_MESSAGES, false),
        Err(hierarchy())
    );
    // H3: a member without the bit could not grant it anyway.
    let r = role(3, E, 2);
    let held = ALL - P::MANAGE_BOTS;
    assert!(roles::role_update(&manager(), held, &r, P::MANAGE_BOTS, false).is_err());
}

#[test]
fn the_owner_granted_capabilities() {
    let all = Capabilities {
        message_content: true,
        members: true,
        presence: true,
        timers: true,
        attachments: true,
        voice: true,
        dms: true,
        review: true,
        storage_bytes: 1 << 20,
        network: vec!["api.example.org".into()],
        local_network: vec!["127.0.0.1:8080".into()],
    };
    let owner = all.owner_granted();
    assert!(owner.message_content && owner.voice && owner.dms && owner.review);
    assert_eq!(owner.network, all.network);
    assert_eq!(owner.local_network, all.local_network);
    assert!(!owner.members && !owner.presence && !owner.timers && !owner.attachments);
    assert_eq!(owner.storage_bytes, 0);
    let rest = all.without_owner_granted();
    assert_eq!(rest.owner_granted(), Capabilities::default());
    assert!(rest.members && rest.presence && rest.timers && rest.attachments);
    assert_eq!(rest.storage_bytes, 1 << 20);
}
