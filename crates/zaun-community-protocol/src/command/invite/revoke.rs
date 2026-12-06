//! `invite.revoke` (§8.6).

use serde::{Deserialize, Serialize};

use crate::command::{BodyError, Validate};
use crate::ids::InviteId;

/// `invite.revoke` (§8.6).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Revoke {
    /// The invitation.
    pub invite_id: InviteId,
}

impl Validate for Revoke {
    fn validate(&self) -> Result<(), BodyError> {
        Ok(())
    }
}
