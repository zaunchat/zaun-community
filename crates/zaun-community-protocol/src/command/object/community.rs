//! Community-level shapes: the host-managed profile, profiles of new members, bindings and
//! signed root rotations (specification §4.6, §6.2, §8.1).

use std::fmt;

use serde::{Deserialize, Serialize};

use crate::command::{BodyError, check};
use crate::ids::{ChannelId, CommunityId, MemberId};
use crate::limits::DISPLAY_NAME;

/// An empty body or response, `{}`. Unknown fields are ignored.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Empty {}

/// The host-managed community profile (§8.1 `community.update`; `community.get`;
/// `community.updated`).
///
/// SPEC: "profile" is never defined. §8.1 names only `system_channel_id` and
/// `default_slowmode_s` as host-managed profile fields, so only these are modelled; other
/// fields a host sends are ignored. Distinct from a member's `profile: {display_name}`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct CommunityProfile {
    /// Where the host posts system notices, if anywhere.
    pub system_channel_id: Option<ChannelId>,
    /// Slowmode applied to new channels, 0–21 600 s.
    #[serde(default)]
    pub default_slowmode_s: u32,
}

/// `profile: {display_name}` of a joining or creating member (§8.1, §8.6, §8.9).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NewProfile {
    /// 1–32 scalars.
    pub display_name: String,
}

impl NewProfile {
    pub(crate) fn check(&self) -> Result<(), BodyError> {
        check::text("profile.display_name", &self.display_name, DISPLAY_NAME)
    }
}

/// `session.welcome.binding` (§6.2).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Binding {
    /// The bound community.
    pub community_id: CommunityId,
    /// The bound member.
    pub member_id: MemberId,
}

/// A `SignedRootRotation` in JSON (§4.6): `{bytes, sig_old, sig_new}`, all base64url.
/// Kept undecoded, like [`crate::json::SignedJson`]; the `signed` module verifies it.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SignedRotation {
    /// Canonical bytes of the `RootRotation`.
    #[serde(with = "crate::b64::bytes")]
    pub bytes: Vec<u8>,
    /// Signature by the retiring root key.
    #[serde(with = "crate::b64::bytes")]
    pub sig_old: Vec<u8>,
    /// Signature by the new root key.
    #[serde(with = "crate::b64::bytes")]
    pub sig_new: Vec<u8>,
}

impl fmt::Debug for SignedRotation {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SignedRotation")
            .field("bytes_len", &self.bytes.len())
            .field("sig_old_len", &self.sig_old.len())
            .field("sig_new_len", &self.sig_new.len())
            .finish()
    }
}
