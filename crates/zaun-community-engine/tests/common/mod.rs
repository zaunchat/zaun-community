//! Fixtures shared by the integration tests. Each test binary uses a subset.
#![allow(dead_code, clippy::unwrap_used, clippy::expect_used)]

use std::path::PathBuf;

use tempfile::TempDir;
use zaun_community_engine::db::Writer;
use zaun_community_engine::repo::communities::{CommunityRecord, CommunityState};
use zaun_community_engine::repo::members::MemberRecord;
use zaun_community_engine::repo::roles::RoleRecord;
use zaun_community_protocol::bits::Permissions;
use zaun_community_protocol::ids::{CommunityId, MemberId, RoleId};
use zaun_community_protocol::model::MembershipState;

/// A fresh storage directory and the `host.db` path inside it.
pub fn temp_db() -> (TempDir, PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("host.db");
    (dir, path)
}

/// A freshly created, migrated database.
pub fn writer() -> (TempDir, Writer) {
    let (dir, path) = temp_db();
    (dir, Writer::open(&path).unwrap())
}

pub fn community_id(byte: u8) -> CommunityId {
    CommunityId::from_bytes([byte; 32])
}

pub fn community_record(owner: Option<MemberId>) -> CommunityRecord {
    CommunityRecord {
        descriptor: b"descriptor".to_vec(),
        descriptor_sig: b"sig".to_vec(),
        revision: 0,
        delegation: b"delegation".to_vec(),
        delegation_sig: b"dsig".to_vec(),
        delegation_epoch: 0,
        delegation_expires_at: None,
        owner_member_id: owner,
        state: CommunityState::Active,
        settings: "{}".to_owned(),
        created_at: 1_700_000_000_000,
    }
}

/// An active member; `key` distinguishes its key and key hash.
pub fn active_member(member: MemberId, key: u8, nickname: &str) -> MemberRecord {
    let mut rec = MemberRecord::pending(member, vec![key; 8], [key; 32], 1_000);
    rec.state = MembershipState::Active;
    rec.joined_at = Some(2_000);
    rec.nickname = Some(nickname.to_owned());
    rec
}

pub fn role(role_id: RoleId, position: i64, permissions: Permissions) -> RoleRecord {
    RoleRecord {
        role_id,
        name: format!("role {position}"),
        permissions,
        position,
        color: None,
        hoist: false,
        mentionable: false,
        created_at: 3_000,
        managed_by: None,
    }
}

/// Inserts community `id` with no owner.
pub fn add_community(w: &mut Writer, id: CommunityId) {
    w.transaction(|tx| {
        zaun_community_engine::repo::communities::insert(tx, id, &community_record(None))
    })
    .unwrap();
}

/// Every user table, in creation order.
pub fn tables(w: &Writer) -> Vec<String> {
    let mut stmt = w
        .conn()
        .prepare(
            "SELECT name FROM sqlite_master WHERE type = 'table' \
             AND name NOT LIKE 'sqlite_%' ORDER BY rowid",
        )
        .unwrap();
    stmt.query_map([], |r| r.get(0))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap()
}
