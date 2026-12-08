//! `automod.rules_updated` and `automod.alert` (§8.17, §9.2).

use crate::prelude::*;

use crate::command::object::{AutomodRule, AutomodSource, AutomodTriggerKind};
use crate::ids::AutomodRuleId;

/// `automod.rules_updated`, on the member stream of the owner and of `MANAGE_COMMUNITY`
/// holders: `{rule_id, rule?}`, the rule as it is now, absent once it is deleted.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AutomodRulesUpdated {
    /// The rule created, changed or deleted.
    pub rule_id: AutomodRuleId,
    /// The rule now; absent when it was deleted.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rule: Option<AutomodRule>,
}

/// `automod.alert`, on the stream of the channel a rule's `alert` action names; the host
/// posts it (`actor_id: null`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AutomodAlert {
    /// The rule that matched.
    pub rule_id: AutomodRuleId,
    /// Its name then.
    pub rule_name: String,
    /// Its trigger's kind.
    pub trigger: AutomodTriggerKind,
    /// The member whose message, name or status matched.
    pub member_id: MemberId,
    /// What was checked.
    pub source: AutomodSource,
    /// The channel of the message (absent for a name or status).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_channel_id: Option<ChannelId>,
    /// The message: the one edited, or the post when it was published.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message_id: Option<MessageId>,
    /// What matched, at most 100 scalars of it; never the whole message.
    pub matched: String,
    /// The rule's actions that were taken (`block`, `alert`, `timeout`).
    pub actions: Vec<String>,
    /// Until when the member is timed out, when a `timeout` action applied.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub timeout_until: Option<u64>,
}
