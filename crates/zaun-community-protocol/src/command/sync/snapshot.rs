//! `sync.snapshot` (§10.1).

use serde::{Deserialize, Serialize};

use super::cursor::PageCursor;
use crate::command::object::{Channel, CommunityProfile, Member, Role};
use crate::command::{BodyError, Validate, check};
use crate::json::SignedJson;
use crate::limits::SNAPSHOT_PAGE;

/// `sync.snapshot` (§10.1).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Snapshot {
    /// Which part.
    pub part: SnapshotPart,
    /// Page start: the last role or channel id of the previous page.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub after: Option<PageCursor>,
    /// 1–100.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limit: Option<u32>,
}

/// `part` (§10.1). SPEC: a plain string, as in the §10.1 request.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SnapshotPart {
    /// Profile, descriptor, delegation and the member's own member object.
    Community,
    /// Role objects.
    Roles,
    /// Visible channel objects with `head_seq`.
    Channels,
}

impl Validate for Snapshot {
    /// The `community` part has one item, so it takes no `after`.
    fn validate(&self) -> Result<(), BodyError> {
        if let Some(limit) = self.limit {
            check::page(limit, SNAPSHOT_PAGE)?;
        }
        if self.part == SnapshotPart::Community && self.after.is_some() {
            return Err(BodyError::bad("after", "the community part has one item"));
        }
        Ok(())
    }
}

/// `sync.snapshot` response (§10.1).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SnapshotPage {
    /// The member stream position the page was read at.
    pub as_of_member_seq: u64,
    /// The items of the requested part.
    pub items: Vec<SnapshotItem>,
    /// The `after` of the next page.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next: Option<PageCursor>,
}

/// One snapshot item; the variant follows the requested part.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum SnapshotItem {
    /// `part: "channels"`.
    Channel(Box<Channel>),
    /// `part: "roles"`.
    Role(Role),
    /// `part: "community"`.
    Community(Box<CommunitySnapshot>),
}

/// The single item of `part: "community"` (§10.1).
///
/// SPEC: the item's field names are not given ("profile, descriptor, delegation, the
/// member's own member object"); `profile`, `descriptor`, `delegation`, `member` are used.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CommunitySnapshot {
    /// Host-managed profile.
    pub profile: CommunityProfile,
    /// Signed descriptor; absent when it is the one the session's welcome gave or confirmed
    /// (§6.2).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub descriptor: Option<SignedJson>,
    /// Signed delegation; absent with the descriptor.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub delegation: Option<SignedJson>,
    /// The member's own member object.
    pub member: Member,
}
