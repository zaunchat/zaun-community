//! `community.update` (§8.1).

use crate::prelude::*;

use crate::command::object::{CommunityProfile, ReviewFailure};
use crate::limits::SLOWMODE_MAX_S;

/// `community.update` (§8.1): host-managed profile fields only.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Update {
    /// `null` clears.
    #[serde(default, skip_serializing_if = "Patch::is_keep")]
    pub system_channel_id: Patch<ChannelId>,
    /// 0–21 600; not nullable.
    #[serde(default, skip_serializing_if = "Patch::is_keep")]
    pub default_slowmode_s: Patch<u32>,
    /// `open` or `closed` (owner only, §8.13 "Review"); not nullable.
    #[serde(default, skip_serializing_if = "Patch::is_keep")]
    pub review_failure: Patch<ReviewFailure>,
}

/// `community.update` response.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProfileResponse {
    /// The updated profile.
    pub profile: CommunityProfile,
}

impl Validate for Update {
    /// SPEC: "any of" is read as "at least one"; an empty update is a bad request.
    fn validate(&self) -> Result<(), BodyError> {
        if self.system_channel_id.is_keep()
            && self.default_slowmode_s.is_keep()
            && self.review_failure.is_keep()
        {
            return Err(BodyError::bad("body", "no field to update"));
        }
        check::not_null("default_slowmode_s", &self.default_slowmode_s)?;
        check::not_null("review_failure", &self.review_failure)?;
        check::set(&self.default_slowmode_s).map_or(Ok(()), |s| {
            check::range("default_slowmode_s", *s, 0, SLOWMODE_MAX_S)
        })
    }
}
