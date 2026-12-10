//! `safety.alert` (§12 "Rate limits"): the host's own notice of a join flood or of a member
//! who keeps sending past its limits, to the owner and `MANAGE_SAFETY` holders.

use crate::prelude::*;

use crate::ids::MemberId;

/// What a `safety.alert` is about.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SafetyAlertKind {
    /// Far more joins than usual: new members are slowed down until `until`.
    Raid,
    /// One member kept sending past its limits and is cooling down until `until`.
    Abuse,
}

/// `safety.alert`, on the member stream of the owner and of `MANAGE_SAFETY` holders; the host
/// posts it (`actor_id: null`). It carries counts and ids only, never content.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SafetyAlert {
    /// What happened.
    pub kind: SafetyAlertKind,
    /// The member, for `abuse`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub member_id: Option<MemberId>,
    /// Joins in the window (`raid`), or cooldowns in it (`abuse`).
    pub count: u32,
    /// The window counted, seconds.
    pub window_s: u32,
    /// Until when the host's own measure (slowing new members down, the cooldown) lasts.
    pub until: u64,
    /// What moderators may do next: `"lockdown"` for a raid.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub suggestion: Option<String>,
}
