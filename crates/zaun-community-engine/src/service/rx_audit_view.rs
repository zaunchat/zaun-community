//! The wire form of a stored audit entry (specification §8.8).

use serde_json::Value;
use zaun_community_protocol::b64;
use zaun_community_protocol::command::object::{AuditChange, AuditEntry, AuditTarget};
use zaun_community_protocol::ids::ChannelId;

use crate::service::audit::rx_audit::AuditRow;

/// Field names that may hold message content, report evidence, secrets or keys. A change of
/// such a field is never sent, even if a handler stored one by mistake (§8.6, §8.8, §11).
const NEVER_SENT: &[&str] = &[
    "content",
    "content_snapshot",
    "embeds",
    "embeds_snapshot",
    "evidence",
    "invite_secret",
    "secret",
    "secret_hash",
    "link",
    "member_key",
    "member_public_key",
    "registration",
];

/// The `target.t` of a stored `target_kind`.
///
/// SPEC: the schema's kinds `admission_policy` and `public_distribution` are not among
/// §8.8's `t` values; the policy is the community's (`community`) and public distribution is
/// a channel setting (`channel`). §8.8's `ban` has no schema kind (bans are stored as
/// `member`).
fn target_kind(kind: &str) -> &str {
    match kind {
        "admission_policy" => "community",
        "public_distribution" => "channel",
        other => other,
    }
}

/// The channel an entry is about: its `channel_id`, or the target when it is a channel.
#[must_use]
pub fn concerned_channel(row: &AuditRow) -> Option<ChannelId> {
    row.channel_id.or_else(|| {
        (target_kind(&row.target_kind) == "channel")
            .then(|| row.target_id.as_deref().and_then(ChannelId::from_slice))
            .flatten()
    })
}

/// `{"field": [old, new]}` as `[{field, old, new}]`, without the [`NEVER_SENT`] fields.
fn changes(text: &str) -> Vec<AuditChange> {
    let Ok(Value::Object(map)) = serde_json::from_str::<Value>(text) else {
        return Vec::new();
    };
    map.into_iter()
        .filter(|(field, _)| !NEVER_SENT.contains(&field.as_str()))
        .map(|(field, value)| {
            let (old, new) = match value {
                Value::Array(mut pair) if pair.len() == 2 => {
                    let new = pair.pop().unwrap_or(Value::Null);
                    (pair.pop().unwrap_or(Value::Null), new)
                }
                other => (Value::Null, other),
            };
            AuditChange { field, old, new }
        })
        .collect()
}

/// The §8.8 entry for `row`; `actor_id` is null for an entry the host made itself.
#[must_use]
pub fn entry(row: AuditRow) -> AuditEntry {
    let t = target_kind(&row.target_kind).to_owned();
    let c = match (t.as_str(), &row.target_id) {
        ("community", _) | (_, None) => None,
        (_, Some(bytes)) => Some(Value::String(b64::encode(bytes))),
    };
    AuditEntry {
        audit_id: row.audit_id,
        actor_id: row.actor,
        action: row.action,
        target: AuditTarget { t, c },
        at: row.at,
        reason: row.reason,
        changes: changes(&row.changes),
    }
}
