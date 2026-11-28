//! JSON bodies of the administration tests: overrides, icons, visibility events.

use serde_json::{Value, json};
use zaun_community_protocol::bits::Permissions as P;
use zaun_community_protocol::ids::{ChannelId, MemberId, RoleId};

use super::about;
use crate::support::Client;

/// A permission set in its wire form (decimal string).
pub fn bits(p: P) -> String {
    p.bits().to_string()
}

/// A role override.
pub fn role(r: RoleId, allow: P, deny: P) -> Value {
    json!({ "target": { "t": "role", "c": r }, "allow": bits(allow), "deny": bits(deny) })
}

/// A member override.
pub fn member(m: MemberId, allow: P, deny: P) -> Value {
    json!({ "target": { "t": "member", "c": m }, "allow": bits(allow), "deny": bits(deny) })
}

/// A `channel.permissions.update` body setting `list`.
pub fn set(list: Value) -> Value {
    json!({ "set": list, "remove": [] })
}

/// The overrides of a private channel: `@everyone` denied `VIEW_CHANNEL`.
pub fn deny_view_everyone() -> Value {
    json!([role(RoleId::EVERYONE, P::empty(), P::VIEW_CHANNEL)])
}

/// `channel.created{access_gained}` events about `ch`.
pub fn gained(client: &Client, ch: ChannelId) -> usize {
    about(client, "channel.created", ch)
        .iter()
        .filter(|e| e["body"]["reason"] == "access_gained")
        .count()
}

/// A minimal PNG signature followed by `tag`, enough for the host's format check.
pub fn png(tag: &[u8]) -> Vec<u8> {
    let mut b = b"\x89PNG\r\n\x1a\n".to_vec();
    b.extend_from_slice(tag);
    b
}
