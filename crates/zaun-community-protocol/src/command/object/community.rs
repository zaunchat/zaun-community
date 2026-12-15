//! Community-level shapes: the host-managed profile, profiles of new members, bindings and
//! signed root rotations (specification §4.6, §6.2, §8.1).

use crate::prelude::*;

use std::fmt;

use crate::command::object::Avatar;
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
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CommunityProfile {
    /// Where the host posts system notices, if anywhere.
    pub system_channel_id: Option<ChannelId>,
    /// Slowmode applied to new channels, 0–21 600 s.
    #[serde(default)]
    pub default_slowmode_s: u32,
    /// What happens to a post or edit when a review bot cannot give its verdict (§8.13
    /// "Review"). Only the owner changes it.
    #[serde(default)]
    pub review_failure: ReviewFailure,
    /// The icon members see (`community.update`, §8.1 "Community pictures"), without its
    /// bytes: fetched by `hash` with `expression.fetch`. Absent: the descriptor's icon, if any.
    /// Capability `profiles.extended`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon: Option<Avatar>,
    /// The community's banner (three times as wide as high), fetched as the icon is.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub banner: Option<Avatar>,
    /// The banner's focus point, as a member's `banner_focus`: 0–100, absent 50.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub banner_focus: Option<u8>,
}

/// A community's `review_failure` (§8.13 "Review"): what a post or edit becomes when a review
/// bot times out, crashes, is disabled or removed, or too many are held already.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReviewFailure {
    /// It is published as if that bot had allowed it (the default).
    #[default]
    Open,
    /// It is refused with `BLOCKED{reason: "review unavailable"}`.
    Closed,
}

impl ReviewFailure {
    /// The `BLOCKED` reason of a refusal under [`ReviewFailure::Closed`].
    pub const UNAVAILABLE: &'static str = "review unavailable";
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

/// A `SignedRootRotation` in JSON (§4.6): `{bytes, sig}`, both base64url.
/// Kept undecoded, like [`crate::json::SignedJson`]; the `signed` module verifies it.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SignedRotation {
    /// Canonical bytes of the `RootRotation`.
    #[serde(with = "crate::b64::bytes")]
    pub bytes: Vec<u8>,
    /// Signature by the new (revealed, pre-committed) root key.
    #[serde(with = "crate::b64::bytes")]
    pub sig: Vec<u8>,
}

impl fmt::Debug for SignedRotation {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SignedRotation")
            .field("bytes_len", &self.bytes.len())
            .field("sig_len", &self.sig.len())
            .finish()
    }
}
