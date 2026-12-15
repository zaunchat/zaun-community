//! `member.banner.upload`, `member.profile.set` and `member.profile.reset` (§8.3 "Profiles"):
//! a member's bio and banner in one community.

use crate::prelude::*;

use crate::banner::{ANIMATED_BYTES_MAX, check_declared};
use crate::command::expression::Upload;
use crate::command::member::AvatarImage;
use crate::limits::{REASON_MAX, check_bio};

/// `member.banner.upload`: one piece of the banner image the member is about to set, as
/// `member.avatar.upload`'s pieces. The response is
/// [`Uploaded`](crate::command::expression::Uploaded).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct BannerUpload(pub Upload);

impl Validate for BannerUpload {
    fn validate(&self) -> Result<(), BodyError> {
        self.0.check(ANIMATED_BYTES_MAX)
    }
}

/// The state-free checks of a declared banner, as a body error.
pub(crate) fn check_banner(image: &AvatarImage) -> Result<(), BodyError> {
    if image.sha3_256.len() != 32 {
        return Err(BodyError::bad("sha3_256", "must be 32 bytes"));
    }
    check_declared(image.declared()).map_err(|f| match f {
        "mime" => BodyError::bad(f, "not a type this kind of banner takes"),
        "width" => BodyError::bad(f, "out of range, or not a multiple of 3"),
        _ => BodyError::bad(f, "a banner is three times as wide as it is high"),
    })
}

/// `member.profile.set`: the actor's own bio and banner. An absent field keeps its value,
/// `null` removes it; at least one is given. The response is the actor's member object.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct ProfileSet {
    /// 1–190 scalars of plain text, trimmed, at most 8 line breaks, no other control
    /// characters ([`check_bio`]).
    #[serde(default, skip_serializing_if = "Patch::is_keep")]
    pub bio: Patch<String>,
    /// The new banner: the member's whole staged `member.banner.upload` with `sha3_256` (or an
    /// image the community already keeps), and what its header must say.
    #[serde(default, skip_serializing_if = "Patch::is_keep")]
    pub banner: Patch<AvatarImage>,
    /// The banner's focus point, percent from the top (0–100; the host clamps others); `null`
    /// returns it to the middle. With a new `banner`, or alone for the banner there is (none:
    /// `CONFLICT{invalid_state}`). A new banner without it starts in the middle.
    #[serde(default, skip_serializing_if = "Patch::is_keep")]
    pub banner_focus: Patch<i64>,
}

impl Validate for ProfileSet {
    fn validate(&self) -> Result<(), BodyError> {
        if self.bio.is_keep() && self.banner.is_keep() && self.banner_focus.is_keep() {
            return Err(BodyError::bad("body", "no field to update"));
        }
        if let Patch::Set(bio) = &self.bio {
            check_bio(bio).map_err(|why| BodyError::bad("bio", why))?;
        }
        if let Patch::Set(image) = &self.banner {
            check_banner(image)?;
        }
        Ok(())
    }
}

/// `member.profile.reset`: a moderator removes another member's bio, banner or both. The
/// response is the member object.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProfileReset {
    /// The member.
    pub member_id: MemberId,
    /// Remove the bio.
    #[serde(default)]
    pub bio: bool,
    /// Remove the banner.
    #[serde(default)]
    pub banner: bool,
    /// ≤ 512 scalars; kept in the audit log.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

impl Validate for ProfileReset {
    fn validate(&self) -> Result<(), BodyError> {
        if !self.bio && !self.banner {
            return Err(BodyError::bad("body", "nothing to reset"));
        }
        check::opt_text("reason", self.reason.as_deref(), (0, REASON_MAX))
    }
}
