//! Member reports (specification §8.10, governance §12, schema.md `reports`).
//!
//! One canonical set: categories `spam`, `harassment`, `illegal`, `exploitation`, `rules`,
//! `other`; statuses `open`, `reviewing`, `resolved`; a resolution's outcome is
//! `action_taken`, `no_action`, `duplicate` or `invalid` (a dismissed report is `resolved`
//! with `no_action` or `invalid`).

use serde::{Deserialize, Serialize};

use super::Embed;
use crate::ids::{ChannelId, MemberId, MessageId, ReportId};

/// A report (§8.10). Only for `MANAGE_REPORTS` holders and, without other reporters' data,
/// the reporter.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Report {
    /// Host-assigned id.
    pub report_id: ReportId,
    /// The category.
    pub category: ReportCategory,
    /// ≤ 2 000 scalars.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    /// The reported member or message.
    pub target: ReportTarget,
    /// Host snapshots of the selected messages.
    pub evidence: Vec<Evidence>,
    /// Some snapshots were left out to keep the report within a frame (items with
    /// `omitted: true`): `report.get` with `evidence_from` set to this index returns them.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub evidence_next: Option<u32>,
    /// The reporter; `null` unless the viewer is the reporter, the owner, or ranks above the
    /// reported member (`top(viewer) > top(reported)`, permissions §4.6). Always sent.
    #[serde(default)]
    pub reporter_id: Option<MemberId>,
    /// Workflow status.
    pub status: ReportStatus,
    /// Set once resolved.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resolution: Option<Resolution>,
    /// Creation time, ms.
    pub created_at: u64,
}

/// `category` (§8.10).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(tag = "t", content = "c", rename_all = "snake_case")]
pub enum ReportCategory {
    /// Spam.
    Spam,
    /// Harassment.
    Harassment,
    /// Illegal content.
    Illegal,
    /// Exploitation.
    Exploitation,
    /// Community rules.
    Rules,
    /// Anything else.
    Other,
}

/// `target: {t: "member"|"message", c}` (§8.10).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(tag = "t", content = "c", rename_all = "snake_case")]
pub enum ReportTarget {
    /// A member.
    Member(MemberId),
    /// A message.
    Message(MessageId),
}

/// One evidence item (§8.10).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Evidence {
    /// The message's channel.
    pub channel_id: ChannelId,
    /// The message.
    pub message_id: MessageId,
    /// The host's snapshot at report time (`content_snapshot?`, §8.10); absent when redacted.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub content_snapshot: Option<String>,
    /// The message's embeds at report time; absent when it had none or when redacted.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub embeds_snapshot: Vec<Embed>,
    /// The snapshot was left out of this response for size; `report.get` with
    /// `evidence_from` returns it (see [`Report::evidence_next`]).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub omitted: bool,
    /// Withheld from this viewer (permissions §4.6).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub redacted: bool,
}

/// `status` (§8.10): a plain string (§7.5), exactly `"open"|"reviewing"|"resolved"`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReportStatus {
    /// New.
    Open,
    /// A moderator is reviewing it.
    Reviewing,
    /// Resolved.
    Resolved,
}

/// `resolution: {outcome, note?, actor_id, at}` (§8.10).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Resolution {
    /// The outcome.
    pub outcome: Outcome,
    /// The moderator's note.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    /// The resolving moderator.
    pub actor_id: MemberId,
    /// Resolution time, ms.
    pub at: u64,
}

/// `outcome` (§8.10).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(tag = "t", content = "c", rename_all = "snake_case")]
pub enum Outcome {
    /// A moderation action was taken separately.
    ActionTaken,
    /// No action.
    NoAction,
    /// Duplicate of another report.
    Duplicate,
    /// Not a valid report.
    Invalid,
}
