//! Helpers of the administration tests (`admin_*.rs`): the owner's root key for signing
//! descriptor revisions, channels, seeded roles and event queries. Each test has
//! `use crate::support;` and `use crate::admin_common;`.
#![allow(
    dead_code,
    missing_debug_implementations,
    clippy::unwrap_used,
    clippy::expect_used
)]

mod json;

#[allow(unused_imports)]
pub use json::*;

use crate::support::{Client, Genesis, Net, T0, ok};
use rusqlite::Connection;
use serde_json::Value;
use zaun_community_engine::repo::member_roles;
use zaun_community_engine::repo::roles::{self, RoleRecord};
use zaun_community_protocol::bits::Permissions;
use zaun_community_protocol::client::owner::publish_body;
use zaun_community_protocol::command::community::DescriptorPublish;
use zaun_community_protocol::crypto::SecretKey;
use zaun_community_protocol::ids::{ChannelId, CommunityId, MemberId, RoleId};
use zaun_community_protocol::signed::{CommunityDescriptor, HostDelegation, Signed, SignedObject};

/// The owner's root and recovery keys and the descriptor and delegation the host last
/// accepted.
pub struct Root {
    pub key: SecretKey,
    /// The recovery (next root) key the current descriptor's `next_root_hash` commits to.
    pub recovery: SecretKey,
    pub current: CommunityDescriptor,
    pub delegation: Signed<HostDelegation>,
}

impl Root {
    /// From the genesis pair of a fixture.
    pub fn of(g: &Genesis) -> Self {
        let key = SecretKey::from_bytes(g.root.expose_secret());
        let recovery = SecretKey::from_bytes(g.recovery.expose_secret());
        let current = CommunityDescriptor::decode_unverified(&g.descriptor.bytes).unwrap();
        let delegation =
            Signed::<HostDelegation>::from_json(&g.delegation, &key.public_key(), 1).unwrap();
        Self {
            key,
            recovery,
            current,
            delegation,
        }
    }

    /// The next revision, edited by `edit`, signed by the current root key.
    pub fn revise(
        &self,
        now: u64,
        edit: impl FnOnce(&mut CommunityDescriptor),
    ) -> (Signed<CommunityDescriptor>, DescriptorPublish) {
        let mut d = zaun_community_protocol::client::owner::next_revision(&self.current, now);
        edit(&mut d);
        publish_body(d, &self.key, None, None).unwrap()
    }

    /// Records an accepted revision.
    pub fn accept(&mut self, signed: &Signed<CommunityDescriptor>) {
        self.current = signed.object().clone();
    }
}

/// A command body as JSON.
pub fn body(b: &DescriptorPublish) -> Value {
    serde_json::to_value(b).unwrap()
}

/// Creates a channel with `body`; returns its id.
pub fn channel(net: &mut Net, by: &mut Client, body: Value) -> ChannelId {
    let ch = ok(&by.call(net, "channel.create", None, body));
    serde_json::from_value(ch["channel_id"].clone()).unwrap()
}

/// A raw connection to the host database, for seeding and inspecting rows.
pub fn raw(net: &Net) -> Connection {
    let conn = Connection::open(&net.path).unwrap();
    conn.busy_timeout(std::time::Duration::from_secs(5))
        .unwrap();
    conn.pragma_update(None, "foreign_keys", "ON").unwrap();
    conn
}

/// Seeds a role at `position` with `perms` and gives it to `member` (role commands are
/// another group's).
pub fn seed_role(
    net: &Net,
    c: CommunityId,
    member: Option<MemberId>,
    perms: Permissions,
    position: i64,
) -> RoleId {
    let conn = raw(net);
    let id = RoleId::random().unwrap();
    let rec = RoleRecord {
        role_id: id,
        name: format!("role {position}"),
        permissions: perms,
        position,
        color: None,
        hoist: false,
        mentionable: false,
        created_at: T0,
        managed_by: None,
    };
    roles::insert(&conn, c, &rec).unwrap();
    if let Some(m) = member {
        member_roles::add(&conn, c, m, id).unwrap();
    }
    id
}

/// Audit actions recorded for `c`, oldest first.
pub fn audit_actions(net: &Net, c: CommunityId) -> Vec<String> {
    let conn = raw(net);
    let mut stmt = conn
        .prepare("SELECT action FROM audit_log WHERE community_id = ?1 ORDER BY seq")
        .unwrap();
    stmt.query_map([c.as_bytes()], |r| r.get(0))
        .unwrap()
        .map(Result::unwrap)
        .collect()
}

/// Events of `kind` about channel `ch` (body or envelope `channel_id`).
pub fn about(client: &Client, kind: &str, ch: ChannelId) -> Vec<Value> {
    let id = serde_json::to_value(ch).unwrap();
    client
        .events_of(kind)
        .into_iter()
        .filter(|e| e["body"]["channel_id"] == id || e["channel_id"] == id)
        .collect()
}

/// The ids of a client's member.
pub fn member_of(client: &Client) -> MemberId {
    client.member.unwrap()
}
