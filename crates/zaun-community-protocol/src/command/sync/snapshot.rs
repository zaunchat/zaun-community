//! `sync.snapshot` (§10.1).

use crate::prelude::*;

use super::cursor::PageCursor;
use crate::command::object::{Channel, CommunityProfile, Expression, Member, Role};
use crate::json::SignedJson;
use crate::limits::SNAPSHOT_PAGE;

/// `sync.snapshot` (§10.1).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Snapshot {
    /// Which part.
    pub part: SnapshotPart,
    /// Page start: the last role or channel id of the previous page.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub after: Option<PageCursor>,
    /// 1–100. Absent for `expressions`: the page holds as many as fit.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limit: Option<u32>,
    /// `expressions` only: the catalogue revision the client holds (§8.16). When it is the
    /// current one the page is empty.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rev: Option<String>,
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
    /// The custom emoji and stickers (§8.16), with the catalogue revision.
    Expressions,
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
        if self.part != SnapshotPart::Expressions && self.rev.is_some() {
            return Err(BodyError::bad("rev", "only the expressions part has one"));
        }
        if self.rev.as_ref().is_some_and(|r| r.len() > 64) {
            return Err(BodyError::too_large("rev", 64));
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
    /// `expressions` only: the catalogue's current revision. Empty `items` with the
    /// revision the request named means the client's catalogue is current.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rev: Option<String>,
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
    /// `part: "expressions"`.
    Expression(Box<Expression>),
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
    /// Admitted members (`probation`, `active`, `suspended`), bots included, as in
    /// `community.get`; absent from hosts before zaun-host 0.11.0. A client decides from it
    /// whether to load every member or only those it shows.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub member_count: Option<u32>,
}
