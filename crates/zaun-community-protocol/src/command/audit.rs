//! `audit.list` (specification §8.8).

use crate::prelude::*;

use super::object::{AUDIT_ACTIONS, AuditEntry};
use super::{BodyError, Validate, check};
use crate::ids::AuditId;

/// `audit.list` (§8.8).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct List {
    /// Only entries older than this one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub before: Option<AuditId>,
    /// 1–100.
    pub limit: u32,
    /// Only this action; one of [`AUDIT_ACTIONS`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub action: Option<String>,
    /// Only entries this member made.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub actor_id: Option<MemberId>,
}

/// `audit.list` response.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Page {
    /// Newest first.
    pub entries: Vec<AuditEntry>,
    /// Older entries exist.
    pub has_more: bool,
}

impl Validate for List {
    fn validate(&self) -> Result<(), BodyError> {
        check::page(self.limit, PAGE_SMALL)?;
        match &self.action {
            Some(action) if !AUDIT_ACTIONS.contains(&action.as_str()) => {
                Err(BodyError::bad("action", "unknown audit action"))
            }
            _ => Ok(()),
        }
    }
}
