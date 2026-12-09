//! Foreign keys, transactions, permission storage and community purge.
#![allow(clippy::unwrap_used)]

use crate::common;

use proptest::prelude::*;
use zaun_community_engine::repo::{communities, member_roles, members, roles};
use zaun_community_protocol::bits::Permissions;
use zaun_community_protocol::ids::{MemberId, RoleId};

#[test]
fn a_member_of_an_unknown_community_is_refused() {
    let (_dir, mut w) = common::writer();
    let m = MemberId::from_bytes([7; 16]);
    let err = w
        .transaction(|tx| {
            members::insert(
                tx,
                common::community_id(1),
                &common::active_member(m, 1, "a"),
                &[1; 8],
            )
        })
        .unwrap_err();
    assert!(err.to_string().contains("FOREIGN KEY"), "{err}");
}

#[test]
fn the_deferred_owner_key_is_checked_at_commit() {
    let (_dir, mut w) = common::writer();
    let (a, owner) = (common::community_id(1), MemberId::from_bytes([7; 16]));
    let record = common::community_record(Some(owner));
    let err = w
        .transaction(|tx| communities::insert(tx, a, &record))
        .unwrap_err();
    assert!(err.to_string().contains("FOREIGN KEY"), "{err}");
    assert_eq!(communities::get(w.conn(), a).unwrap(), None, "rolled back");

    w.transaction(|tx| {
        communities::insert(tx, a, &record)?;
        members::insert(tx, a, &common::active_member(owner, 1, "owner"), &[1; 8])
    })
    .unwrap();
    assert_eq!(communities::get(w.conn(), a).unwrap(), Some(record));
}

#[test]
fn an_error_rolls_the_whole_transaction_back() {
    let (_dir, mut w) = common::writer();
    let a = common::community_id(1);
    let result: rusqlite::Result<()> = w.transaction(|tx| {
        communities::insert(tx, a, &common::community_record(None))?;
        Err(rusqlite::Error::QueryReturnedNoRows)
    });
    assert!(result.is_err());
    assert_eq!(communities::get(w.conn(), a).unwrap(), None);
}

fn round_trip(perms: Permissions) -> Permissions {
    let (_dir, mut w) = common::writer();
    let (a, r) = (common::community_id(1), RoleId::from_bytes([9; 16]));
    common::add_community(&mut w, a);
    w.transaction(|tx| roles::insert(tx, a, &common::role(r, 1, perms)))
        .unwrap();
    roles::get(w.conn(), a, r).unwrap().unwrap().permissions
}

#[test]
fn unknown_high_permission_bits_survive_sqlite() {
    let perms = Permissions::from_bits_retain(1 << 63 | Permissions::VIEW_CHANNEL.bits());
    assert_eq!(round_trip(perms).bits(), perms.bits());
    assert_eq!(
        round_trip(Permissions::from_bits_retain(u64::MAX)).bits(),
        u64::MAX
    );
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(32))]
    #[test]
    fn any_permission_bits_survive_sqlite(bits in any::<u64>()) {
        prop_assert_eq!(round_trip(Permissions::from_bits_retain(bits)).bits(), bits);
    }
}

#[test]
fn deleting_a_community_purges_its_members_roles_and_assignments() {
    let (_dir, mut w) = common::writer();
    let (a, b) = (common::community_id(1), common::community_id(2));
    let (m, r) = (MemberId::from_bytes([7; 16]), RoleId::from_bytes([9; 16]));
    for c in [a, b] {
        w.transaction(|tx| {
            communities::insert(tx, c, &common::community_record(Some(m)))?;
            members::insert(tx, c, &common::active_member(m, 1, "owner"), &[1; 8])?;
            roles::insert(tx, c, &common::role(r, 1, Permissions::empty()))?;
            member_roles::add(tx, c, m, r)
        })
        .unwrap();
    }
    w.transaction(|tx| {
        tx.execute(
            "DELETE FROM communities WHERE community_id = ?1",
            [a.as_bytes()],
        )
    })
    .unwrap();
    assert_eq!(members::get(w.conn(), a, m).unwrap(), None);
    assert_eq!(roles::get(w.conn(), a, r).unwrap(), None);
    assert!(member_roles::list(w.conn(), a, m).unwrap().is_empty());
    assert_eq!(
        member_roles::list(w.conn(), b, m).unwrap(),
        vec![r],
        "B untouched"
    );
}

/// Regression: composite `ON DELETE SET NULL` foreign keys also nulled `community_id`, so
/// deleting a landing channel, an invitation or a community with a pending request failed.
#[test]
fn deleting_channels_invites_and_communities_with_references_succeeds() {
    let (_dir, mut w) = common::writer();
    let (a, m) = (common::community_id(1), MemberId::from_bytes([7; 16]));
    let (ch, inv, pending) = ([5u8; 16], [6u8; 16], MemberId::from_bytes([8; 16]));
    let setup = |w: &mut zaun_community_engine::db::Writer, secret: u8| {
        w.transaction(|tx| {
            communities::insert(tx, a, &common::community_record(Some(m)))?;
            members::insert(tx, a, &common::active_member(m, 1, "owner"), &[1; 8])?;
            members::insert(tx, a, &common::active_member(pending, 2, "p"), &[2; 8])?;
            tx.execute(
                "INSERT INTO channels (community_id, channel_id, kind, name, position, created_at)
                 VALUES (?1, ?2, 'text', 'general', 0, 1)",
                rusqlite::params![a.as_bytes(), ch],
            )?;
            tx.execute(
                "INSERT INTO invites (community_id, invite_id, secret_hash, created_by, channel_id, created_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, 1)",
                rusqlite::params![a.as_bytes(), inv, [secret; 32], m.as_bytes(), ch],
            )?;
            tx.execute(
                "INSERT INTO membership_requests (community_id, member_id, via_invite, created_at, expires_at)
                 VALUES (?1, ?2, ?3, 1, 2)",
                rusqlite::params![a.as_bytes(), pending.as_bytes(), inv],
            )
        })
        .unwrap();
    };
    let count = |w: &zaun_community_engine::db::Writer, table: &str| -> i64 {
        w.conn()
            .query_row(&format!("SELECT count(*) FROM {table}"), [], |r| r.get(0))
            .unwrap()
    };

    setup(&mut w, 1);
    w.transaction(|tx| tx.execute("DELETE FROM channels", []))
        .unwrap();
    assert_eq!(
        count(&w, "invites"),
        0,
        "a landing channel's invites go with it"
    );
    assert_eq!(
        count(&w, "membership_requests"),
        1,
        "requests survive their invite"
    );
    w.transaction(|tx| tx.execute("DELETE FROM communities", []))
        .unwrap();
    assert_eq!(count(&w, "membership_requests"), 0);

    setup(&mut w, 2);
    w.transaction(|tx| tx.execute("DELETE FROM invites", []))
        .unwrap();
    w.transaction(|tx| tx.execute("DELETE FROM communities", []))
        .unwrap();
    for table in ["members", "channels", "invites", "membership_requests"] {
        assert_eq!(count(&w, table), 0, "{table}");
    }
}
