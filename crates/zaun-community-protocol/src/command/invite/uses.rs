//! `invite.uses` (§8.6).

use crate::prelude::*;

use crate::command::object::InviteUse;
use crate::ids::InviteId;

/// `invite.uses` (§8.6). Page size 1–100 (§12).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Uses {
    /// The invitation.
    pub invite_id: InviteId,
    /// Page start (exclusive).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub after: Option<MemberId>,
    /// 1–100.
    pub limit: u32,
}

/// `invite.uses` response.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UsePage {
    /// Members admitted through the invitation.
    pub members: Vec<InviteUse>,
    /// The `after` of the next page; absent on the last page.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next: Option<MemberId>,
}

impl Validate for Uses {
    fn validate(&self) -> Result<(), BodyError> {
        check::page(self.limit, PAGE_SMALL)
    }
}
