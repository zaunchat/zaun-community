//! Report commands (specification §8.10). Most respond with a
//! [`Report`].

use serde::{Deserialize, Serialize};

use super::object::{Outcome, Report, ReportCategory, ReportStatus, ReportTarget};
use super::{BodyError, Validate, check};
use crate::ids::{MessageId, ReportId};
use crate::limits::{PAGE_SMALL, REASON_MAX, REPORT_DESCRIPTION_MAX, REPORT_EVIDENCE_MAX};

/// `report.create` (§8.10).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Create {
    /// The category.
    pub category: ReportCategory,
    /// ≤ 2 000 scalars.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    /// The reported member or message.
    pub target: ReportTarget,
    /// 0–20 messages selected by the reporter, each once.
    pub evidence_message_ids: Vec<MessageId>,
}

/// `report.create` response.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Created {
    /// The new report.
    pub report_id: ReportId,
}

/// `report.list` (§8.10).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct List {
    /// Only this status.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub status: Option<ReportStatus>,
    /// Page start (exclusive).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub after: Option<ReportId>,
    /// 1–100.
    pub limit: u32,
}

/// `report.list` response: `reports`, `next?` (§8.10).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Page {
    /// Reports visible to the moderator.
    pub reports: Vec<Report>,
    /// The `after` for the next page; absent on the last page.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next: Option<ReportId>,
}

/// `report.get` (§8.10).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Get {
    /// The report.
    pub report_id: ReportId,
    /// The first evidence item whose snapshot to return (0–19, default 0): the previous
    /// answer's `evidence_next`.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub evidence_from: u32,
}

#[allow(clippy::trivially_copy_pass_by_ref)]
const fn is_zero(n: &u32) -> bool {
    *n == 0
}

/// `report.review` (§8.10): `open` → `reviewing`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Review {
    /// The report.
    pub report_id: ReportId,
}

/// `report.resolve` (§8.10): `note?` is ≤ 512 scalars.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Resolve {
    /// The report.
    pub report_id: ReportId,
    /// The outcome.
    pub outcome: Outcome,
    /// ≤ 512 scalars.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}

impl Validate for Create {
    fn validate(&self) -> Result<(), BodyError> {
        check::opt_text(
            "description",
            self.description.as_deref(),
            (0, REPORT_DESCRIPTION_MAX),
        )?;
        check::count(
            "evidence_message_ids",
            self.evidence_message_ids.len(),
            REPORT_EVIDENCE_MAX,
        )?;
        check::unique("evidence_message_ids", &self.evidence_message_ids)
    }
}

impl Validate for List {
    fn validate(&self) -> Result<(), BodyError> {
        check::page(self.limit, PAGE_SMALL)
    }
}

impl Validate for Get {
    fn validate(&self) -> Result<(), BodyError> {
        let last = u32::try_from(REPORT_EVIDENCE_MAX - 1).unwrap_or(u32::MAX);
        check::range("evidence_from", self.evidence_from, 0, last)
    }
}

impl Validate for Review {
    fn validate(&self) -> Result<(), BodyError> {
        Ok(())
    }
}

impl Validate for Resolve {
    fn validate(&self) -> Result<(), BodyError> {
        check::opt_text("note", self.note.as_deref(), (0, REASON_MAX))
    }
}
