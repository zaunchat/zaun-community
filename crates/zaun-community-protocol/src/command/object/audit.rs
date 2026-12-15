//! Audit-log entries (specification §8.8).

use crate::prelude::*;

use serde_json::Value;

use crate::ids::AuditId;

/// Every audit action of §8.8, expanded from its `a.b|c` notation.
///
/// SPEC: governance §8 names the ban entry `member.banned`; §8.8's `member.ban` is used.
pub const AUDIT_ACTIONS: &[&str] = &[
    "channel.create",
    "channel.update",
    "channel.delete",
    "channel.permissions_update",
    "role.create",
    "role.update",
    "role.delete",
    "role.reorder",
    "member.roles_update",
    "member.update",
    "member.avatar.reset",
    "member.profile.reset",
    "member.kick",
    "member.ban",
    "member.unban",
    "member.timeout",
    "message.delete",
    "message.pin",
    "message.unpin",
    "reaction.clear",
    "message.bulk_delete",
    "invite.create",
    "invite.revoke",
    "community.update",
    "community.descriptor_publish",
    "membership.approve",
    "membership.reject",
    "membership.suspend",
    "membership.restore",
    "membership.probation_end",
    "admission.policy_update",
    "lockdown.enable",
    "lockdown.update",
    "lockdown.disable",
    "lockdown.expire",
    "report.review",
    "report.resolve",
    "channel.public_distribution",
    "voice.moderate",
    "bot.install",
    "bot.update",
    "bot.grant",
    "bot.enable",
    "bot.disable",
    "bot.remove",
    "bot.register",
    "bot.configure",
    "bot.crashed",
    "message.block",
    "attachment.keep",
    "expression.create",
    "expression.update",
    "expression.delete",
    "automod.rule_create",
    "automod.rule_update",
    "automod.rule_delete",
    "automod.triggered",
    "command.permissions_update",
    "bot.logs",
    "ratelimit.raid",
    "ratelimit.cooldown",
];

/// An audit entry (§8.8).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AuditEntry {
    /// Host-assigned id.
    pub audit_id: AuditId,
    /// The acting member; `null` (always written) when the host itself acted: a timer's
    /// `lockdown.expire`, `membership.probation_end` or `membership.restore` (§8.8, as §7.4
    /// for host-initiated events).
    pub actor_id: Option<MemberId>,
    /// One of [`AUDIT_ACTIONS`] (kept as text so newer actions still parse).
    pub action: String,
    /// What was acted on.
    pub target: AuditTarget,
    /// Time, ms.
    pub at: u64,
    /// The moderator's reason.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    /// Field changes; never message content or report evidence.
    pub changes: Vec<AuditChange>,
}

/// `target: {t, c}` of an audit entry.
///
/// SPEC: the variants are never listed, so `t` is kept as text and `c` as raw JSON.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AuditTarget {
    /// The kind of target (`channel`, `role`, `member`, …).
    pub t: String,
    /// Its id or content.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub c: Option<Value>,
}

/// `changes: [{field, old, new}]`. SPEC: value types are never given; raw JSON.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AuditChange {
    /// The changed field.
    pub field: String,
    /// Its old value.
    pub old: Value,
    /// Its new value.
    pub new: Value,
}
