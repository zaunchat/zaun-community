//! Tenant isolation (ADR-0008, specification §2): ids are scoped by `CommunityId`, in the
//! repository API and in the database's composite foreign keys.
#![allow(clippy::unwrap_used)]

use crate::common;

use zaun_community_engine::repo::{member_roles, members, roles};
use zaun_community_protocol::bits::Permissions;
use zaun_community_protocol::ids::{MemberId, RoleId};

#[test]
fn the_same_member_id_in_two_communities_resolves_independently() {
    let (_dir, mut w) = common::writer();
    let (a, b, unknown) = (
        common::community_id(1),
        common::community_id(2),
        common::community_id(3),
    );
    let m = MemberId::from_bytes([7; 16]);
    let (in_a, in_b) = (
        common::active_member(m, 10, "alice"),
        common::active_member(m, 20, "bob"),
    );
    w.transaction(|tx| {
        for c in [a, b] {
            zaun_community_engine::repo::communities::insert(
                tx,
                c,
                &common::community_record(None),
            )?;
        }
        members::insert(tx, a, &in_a, &[10; 8])?;
        members::insert(tx, b, &in_b, &[20; 8])
    })
    .unwrap();

    assert_eq!(members::get(w.conn(), a, m).unwrap(), Some(in_a));
    assert_eq!(members::get(w.conn(), b, m).unwrap(), Some(in_b));
    assert_eq!(members::get(w.conn(), unknown, m).unwrap(), None);
    // The key is read on its own, from the right community.
    assert_eq!(members::key(w.conn(), a, m).unwrap(), Some(vec![10; 8]));
    assert_eq!(members::key(w.conn(), b, m).unwrap(), Some(vec![20; 8]));
    assert_eq!(members::key(w.conn(), unknown, m).unwrap(), None);
    assert_eq!(
        members::get(w.conn(), a, MemberId::from_bytes([8; 16])).unwrap(),
        None
    );
}

#[test]
fn roles_and_assignments_do_not_leak_across_communities() {
    let (_dir, mut w) = common::writer();
    let (a, b) = (common::community_id(1), common::community_id(2));
    let (m, r) = (MemberId::from_bytes([7; 16]), RoleId::from_bytes([9; 16]));
    let role_a = common::role(r, 1, Permissions::VIEW_CHANNEL);
    let role_b = common::role(r, 1, Permissions::BAN_MEMBERS);
    for c in [a, b] {
        common::add_community(&mut w, c);
    }
    w.transaction(|tx| {
        members::insert(tx, a, &common::active_member(m, 1, "a"), &[1; 8])?;
        members::insert(tx, b, &common::active_member(m, 2, "b"), &[2; 8])?;
        roles::insert(tx, a, &role_a)?;
        roles::insert(tx, b, &role_b)?;
        member_roles::add(tx, a, m, r)
    })
    .unwrap();

    assert_eq!(roles::get(w.conn(), a, r).unwrap(), Some(role_a));
    assert_eq!(roles::get(w.conn(), b, r).unwrap(), Some(role_b));
    assert_eq!(member_roles::list(w.conn(), a, m).unwrap(), vec![r]);
    assert_eq!(
        member_roles::list(w.conn(), b, m).unwrap(),
        Vec::<RoleId>::new()
    );
    let removed = w
        .transaction(|tx| {
            Ok::<_, rusqlite::Error>((
                member_roles::remove(tx, b, m, r)?,
                member_roles::remove(tx, a, m, r)?,
            ))
        })
        .unwrap();
    assert_eq!(
        removed,
        (false, true),
        "removing under B must not touch A's assignment"
    );
}

#[test]
fn the_database_refuses_a_row_pointing_into_another_community() {
    let (_dir, mut w) = common::writer();
    let (a, b) = (common::community_id(1), common::community_id(2));
    let (m, r) = (MemberId::from_bytes([7; 16]), RoleId::from_bytes([9; 16]));
    for c in [a, b] {
        common::add_community(&mut w, c);
    }
    w.transaction(|tx| {
        members::insert(tx, a, &common::active_member(m, 1, "a"), &[1; 8])?;
        roles::insert(tx, b, &common::role(r, 1, Permissions::empty()))
    })
    .unwrap();
    // Member in A, role only in B: the composite foreign key rejects the assignment.
    let err = w
        .transaction(|tx| member_roles::add(tx, a, m, r))
        .unwrap_err();
    assert!(err.to_string().contains("FOREIGN KEY"), "{err}");
    let err = w
        .transaction(|tx| member_roles::add(tx, b, m, r))
        .unwrap_err();
    assert!(err.to_string().contains("FOREIGN KEY"), "{err}");
}

#[test]
fn everyone_is_never_stored_as_an_assignment() {
    let (_dir, mut w) = common::writer();
    let a = common::community_id(1);
    let m = MemberId::from_bytes([7; 16]);
    common::add_community(&mut w, a);
    w.transaction(|tx| {
        members::insert(tx, a, &common::active_member(m, 1, "a"), &[1; 8])?;
        roles::insert(
            tx,
            a,
            &common::role(RoleId::EVERYONE, 0, Permissions::VIEW_CHANNEL),
        )
    })
    .unwrap();
    let err = w
        .transaction(|tx| member_roles::add(tx, a, m, RoleId::EVERYONE))
        .unwrap_err();
    assert!(err.to_string().contains("CHECK"), "{err}");
}
