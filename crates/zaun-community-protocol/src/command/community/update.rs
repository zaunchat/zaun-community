//! `community.update` (§8.1).

use crate::prelude::*;

use crate::command::member::{AvatarImage, check_banner};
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
    /// The community's icon as members see it (§8.1 "Community pictures"): square, an
    /// avatar's formats and limits; the actor's staged `community.picture.upload` (slot
    /// `icon`) with `sha3_256`, or an image the community already keeps. `null` removes it.
    #[serde(default, skip_serializing_if = "Patch::is_keep")]
    pub icon: Patch<AvatarImage>,
    /// The community's banner: three times as wide as high, a member banner's formats and
    /// limits; staged with slot `banner`. `null` removes it.
    #[serde(default, skip_serializing_if = "Patch::is_keep")]
    pub banner: Patch<AvatarImage>,
    /// The banner's focus point, as `member.profile.set`'s `banner_focus`.
    #[serde(default, skip_serializing_if = "Patch::is_keep")]
    pub banner_focus: Patch<i64>,
}

/// `community.update` response.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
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
            && self.icon.is_keep()
            && self.banner.is_keep()
            && self.banner_focus.is_keep()
        {
            return Err(BodyError::bad("body", "no field to update"));
        }
        check::not_null("default_slowmode_s", &self.default_slowmode_s)?;
        check::not_null("review_failure", &self.review_failure)?;
        if let Patch::Set(icon) = &self.icon {
            check_icon(icon)?;
        }
        if let Patch::Set(banner) = &self.banner {
            check_banner(banner)?;
        }
        check::set(&self.default_slowmode_s).map_or(Ok(()), |s| {
            check::range("default_slowmode_s", *s, 0, SLOWMODE_MAX_S)
        })
    }
}

/// The state-free checks of a declared community icon: an avatar's.
fn check_icon(image: &AvatarImage) -> Result<(), BodyError> {
    if image.sha3_256.len() != 32 {
        return Err(BodyError::bad("sha3_256", "must be 32 bytes"));
    }
    crate::avatar::check_declared(image.declared()).map_err(|field| match field {
        "mime" => BodyError::bad(field, "not a type this kind of icon takes"),
        "width" => BodyError::bad(field, "out of range"),
        _ => BodyError::bad(field, "an icon is square"),
    })
}
