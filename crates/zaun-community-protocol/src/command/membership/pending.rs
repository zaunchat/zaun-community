//! `membership.pending` (§8.9).

use serde::{Deserialize, Serialize};

use crate::command::object::Member;
use crate::command::{BodyError, Validate, check};
use crate::ids::MemberId;
use crate::limits::PAGE_SMALL;

/// `membership.pending` (§8.9).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Pending {
    /// Page start (exclusive).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub after: Option<MemberId>,
    /// 1–100.
    pub limit: u32,
}

/// `membership.pending` response.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PendingPage {
    /// Pending members with `note` and `admission`.
    pub members: Vec<Member>,
    /// The `after` of the next page; absent on the last page.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next: Option<MemberId>,
}

impl Validate for Pending {
    /// SPEC: §8.9 gives `limit ≤ 100`; §12's page-size row omits `membership.pending`.
    fn validate(&self) -> Result<(), BodyError> {
        check::page(self.limit, PAGE_SMALL)
    }
}
