//! `invite.list` (§8.6).

use crate::prelude::*;

use crate::command::object::InviteSummary;
use crate::ids::InviteId;

/// `invite.list` (§8.6).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct List {
    /// Page start (exclusive).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub after: Option<InviteId>,
    /// 1–100.
    pub limit: u32,
}

/// `invite.list` response.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Page {
    /// All invitations (`MANAGE_INVITES`) or the caller's own.
    pub invites: Vec<InviteSummary>,
    /// The `after` of the next page; absent on the last page.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next: Option<InviteId>,
}

impl Validate for List {
    fn validate(&self) -> Result<(), BodyError> {
        check::page(self.limit, PAGE_SMALL)
    }
}
