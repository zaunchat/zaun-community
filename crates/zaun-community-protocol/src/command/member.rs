//! Member commands (specification §8.3). Most respond with a
//! [`Member`] or `{}`. Paged lists answer with `next?`, the `after`
//! of the next page, absent on the last page (§8.3).

mod ban;
mod validate;

pub use ban::{BAN_TARGETS_MAX, BanDone, BanMember, BanRefusal, BanRefused, Banned};

use serde::{Deserialize, Serialize};

use super::check;
use super::object::{Ban, Member};
use crate::ids::{BanId, MemberId, RoleId};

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

/// `member.get` (§8.3).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Get {
    /// The member.
    pub member_id: MemberId,
}

/// `member.update` (§8.3): a display-name change.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Update {
    /// The member (self or another).
    pub member_id: MemberId,
    /// 1–32 scalars.
    pub display_name: String,
}

/// `member.roles.update` (§8.3).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RolesUpdate {
    /// The member.
    pub member_id: MemberId,
    /// Roles to assign; never `@everyone`.
    pub add: Vec<RoleId>,
    /// Roles to remove; never `@everyone`.
    pub remove: Vec<RoleId>,
}

/// `member.kick` (§8.3).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Kick {
    /// The member.
    pub member_id: MemberId,
    /// ≤ 512 scalars.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

/// `member.unban` (§8.3).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Unban {
    /// The ban record.
    pub ban_id: BanId,
}

/// `member.bans` (§8.3).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Bans {
    /// Page start (exclusive).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub after: Option<BanId>,
    /// 1–100.
    pub limit: u32,
}

/// `member.bans` response.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BanPage {
    /// Ban records.
    pub bans: Vec<Ban>,
    /// The `after` of the next page; absent on the last page.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next: Option<BanId>,
}

/// `member.timeout` (§8.3). `until` is absolute; the 28-day bound needs the host clock, so
/// it is checked by [`Command::validate_at`](super::Command::validate_at).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Timeout {
    /// The member.
    pub member_id: MemberId,
    /// End of the timeout, ms; `null` clears. Required.
    #[serde(deserialize_with = "check::nullable::deserialize")]
    pub until: Option<u64>,
    /// ≤ 512 scalars.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::BanPage;
    use crate::ids::BanId;

    #[test]
    fn ban_page_next_is_absent_on_the_last_page() {
        let last: BanPage = serde_json::from_value(json!({ "bans": [] })).unwrap();
        assert_eq!(last.next, None);
        assert_eq!(serde_json::to_value(&last).unwrap(), json!({ "bans": [] }));
        let id = BanId::from_slice(&[7; 16]).unwrap();
        let page = BanPage {
            bans: Vec::new(),
            next: Some(id),
        };
        let wire = serde_json::to_value(&page).unwrap();
        assert_eq!(wire["next"], serde_json::to_value(id).unwrap());
        assert_eq!(serde_json::from_value::<BanPage>(wire).unwrap(), page);
    }
}
