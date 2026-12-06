//! `member.list` (§8.3).

use serde::{Deserialize, Serialize};

use crate::command::object::Member;
use crate::command::{BodyError, Validate, check};
use crate::ids::MemberId;
use crate::limits::PAGE_LARGE;

/// `member.list` (§8.3).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct List {
    /// Page start (exclusive): the last member of the previous page, in `order`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub after: Option<MemberId>,
    /// 1–200.
    pub limit: u32,
    /// Page order; `id` when absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub order: Option<MemberOrder>,
    /// Only members whose join time is after this, ms. The join time is `joined_at`, or the
    /// request time of a `pending` member.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub joined_after: Option<u64>,
}

/// `member.list` order (§8.3).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MemberOrder {
    /// By member id (the default).
    #[default]
    Id,
    /// By join time, oldest first, then member id: newest joins are the last pages.
    Joined,
}

/// `member.list` response.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Page {
    /// Members visible to the viewer.
    pub members: Vec<Member>,
    /// The `after` of the next page.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next: Option<MemberId>,
}

impl Validate for List {
    fn validate(&self) -> Result<(), BodyError> {
        check::page(self.limit, PAGE_LARGE)?;
        self.joined_after
            .map_or(Ok(()), |t| check::json_safe("joined_after", t))
    }
}
