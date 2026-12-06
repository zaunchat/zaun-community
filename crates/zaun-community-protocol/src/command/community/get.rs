//! `community.get` (§8.1).

use serde::{Deserialize, Serialize};

use crate::command::object::CommunityProfile;
use crate::command::{BodyError, Validate};
use crate::ids::MemberId;
use crate::json::SignedJson;

/// `community.get` (`{}`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Get {}

/// `community.get` response.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Info {
    /// Signed descriptor.
    pub descriptor: SignedJson,
    /// Signed delegation.
    pub delegation: SignedJson,
    /// Host-managed profile.
    pub profile: CommunityProfile,
    /// The owner's member id.
    pub owner_id: MemberId,
}

impl Validate for Get {
    fn validate(&self) -> Result<(), BodyError> {
        Ok(())
    }
}
