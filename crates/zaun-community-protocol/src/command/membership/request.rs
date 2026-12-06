//! `membership.request` (§8.9).

use serde::{Deserialize, Serialize};

use crate::command::object::NewProfile;
use crate::command::{BodyError, Validate, check};
use crate::json::SignedJson;
use crate::keys::PublicKey;
use crate::limits::REQUEST_NOTE_MAX;

/// `membership.request` (§8.9). Unbound; responds with [`crate::command::invite::Admitted`]. The
/// target community is the envelope's `community_id`, as for `invite.redeem` (§7.1).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Request {
    /// The requesting member's key.
    pub member_public_key: PublicKey,
    /// Signed `MemberKeyRegistration`, purpose 3.
    pub registration: SignedJson,
    /// The requesting member's display profile.
    pub profile: NewProfile,
    /// ≤ 500 scalars, shown to approvers.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}

impl Validate for Request {
    fn validate(&self) -> Result<(), BodyError> {
        self.profile.check()?;
        check::opt_text("note", self.note.as_deref(), (0, REQUEST_NOTE_MAX))
    }
}
