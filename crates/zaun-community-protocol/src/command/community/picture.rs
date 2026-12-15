//! `community.picture.upload` (§8.1 "Community pictures"): the pieces of the icon or banner a
//! member with `MANAGE_COMMUNITY` is about to set with `community.update`.

use crate::prelude::*;

use crate::command::expression::Upload;

/// Which community picture.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PictureSlot {
    /// The square icon (an avatar's shape and limits).
    Icon,
    /// The wide banner (a member banner's shape and limits).
    Banner,
}

impl PictureSlot {
    /// The largest image of this slot, bytes.
    #[must_use]
    pub const fn bytes_max(self) -> u64 {
        match self {
            Self::Icon => crate::avatar::ANIMATED_BYTES_MAX,
            Self::Banner => crate::banner::ANIMATED_BYTES_MAX,
        }
    }

    /// The slot's name on the wire.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Icon => "icon",
            Self::Banner => "banner",
        }
    }
}

/// `community.picture.upload`: one piece of a community picture, as `member.avatar.upload`'s
/// pieces, with the slot it is for; one image staged per member and slot. The response is
/// [`Uploaded`](crate::command::expression::Uploaded).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PictureUpload {
    /// `icon` or `banner`.
    pub slot: PictureSlot,
    /// The piece.
    #[serde(flatten)]
    pub upload: Upload,
}

impl Validate for PictureUpload {
    fn validate(&self) -> Result<(), BodyError> {
        self.upload.check(self.slot.bytes_max())
    }
}
