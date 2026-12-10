//! `member.list` (§8.3).

use crate::prelude::*;

use crate::command::object::Member;

/// `member.list` (§8.3).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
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
    /// Only members whose display name starts with this, ignoring case (Unicode lowercase):
    /// 1–32 scalars.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub query: Option<String>,
    /// Only members holding this role; never `@everyone`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub role_id: Option<RoleId>,
}

/// `member.list`'s `query`, in scalars at most.
pub const MEMBER_QUERY_MAX: usize = 32;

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
        check::opt_text("query", self.query.as_deref(), (1, MEMBER_QUERY_MAX))?;
        check::not_everyone("role_id", self.role_id.iter())?;
        self.joined_after
            .map_or(Ok(()), |t| check::json_safe("joined_after", t))
    }
}
