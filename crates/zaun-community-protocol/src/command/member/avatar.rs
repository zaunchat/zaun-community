//! `member.avatar.upload`, `member.avatar.set` and `member.avatar.reset` (§8.3 "Avatars").

use crate::prelude::*;

use crate::avatar::{ANIMATED_BYTES_MAX, Declared, check_declared};
use crate::command::expression::Upload;
use crate::limits::REASON_MAX;

/// `member.avatar.upload`: one piece of the avatar image the member is about to set, as
/// `expression.upload`'s pieces (`size` up to 1 MiB). The response is
/// [`Uploaded`](crate::command::expression::Uploaded).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct AvatarUpload(pub Upload);

impl Validate for AvatarUpload {
    fn validate(&self) -> Result<(), BodyError> {
        self.0.check(ANIMATED_BYTES_MAX)
    }
}

/// The image `member.avatar.set` names: the member's whole staged upload with `sha3_256`,
/// and what its header must say.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AvatarImage {
    /// Still: `image/webp`, `image/png` or `image/jpeg`. Animated: `image/webp` or
    /// `image/gif`.
    pub mime: String,
    /// SHA3-256 of the image, base64url.
    #[serde(with = "crate::b64::bytes")]
    pub sha3_256: Vec<u8>,
    /// Pixels: still 64–512, animated 1–256.
    pub width: u32,
    /// Pixels: equal to `width`.
    pub height: u32,
    /// More than one frame.
    pub animated: bool,
}

impl AvatarImage {
    /// The declared shape, for [`crate::avatar::check`].
    #[must_use]
    pub fn declared(&self) -> Declared<'_> {
        Declared {
            mime: &self.mime,
            width: self.width,
            height: self.height,
            animated: self.animated,
        }
    }
}

/// `member.avatar.set`: the actor's own avatar; `image: null` removes it. The response is the
/// actor's member object.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AvatarSet {
    /// The new avatar, or `null`. Required.
    #[serde(deserialize_with = "check::nullable::deserialize")]
    pub image: Option<AvatarImage>,
}

impl Validate for AvatarSet {
    fn validate(&self) -> Result<(), BodyError> {
        let Some(image) = &self.image else {
            return Ok(());
        };
        if image.sha3_256.len() != 32 {
            return Err(BodyError::bad("sha3_256", "must be 32 bytes"));
        }
        check_declared(image.declared()).map_err(|field| match field {
            "mime" => BodyError::bad(field, "not a type this kind of avatar takes"),
            "width" => BodyError::bad(field, "out of range"),
            _ => BodyError::bad(field, "an avatar is square"),
        })
    }
}

/// `member.avatar.reset`: a moderator removes another member's avatar. The response is the
/// member object.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AvatarReset {
    /// The member.
    pub member_id: MemberId,
    /// ≤ 512 scalars; kept in the audit log.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

impl Validate for AvatarReset {
    fn validate(&self) -> Result<(), BodyError> {
        check::opt_text("reason", self.reason.as_deref(), (0, REASON_MAX))
    }
}
