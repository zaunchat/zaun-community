//! Community commands (specification §8.1).

mod validate;

use serde::{Deserialize, Serialize};

use super::check;
use super::object::{CommunityProfile, Cursors, NewProfile, SignedRotation};
use crate::ids::{ChannelId, CommunityId, MemberId};
use crate::json::{Patch, SignedJson};
use crate::keys::PublicKey;
pub use crate::limits::ROTATIONS_PAGE;

/// `community.create` (§8.1). The envelope's `community_id` names the target.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Create {
    /// Signed `CommunityDescriptor`, revision 1.
    pub descriptor: SignedJson,
    /// Signed `HostDelegation` naming this host.
    pub delegation: SignedJson,
    /// The creator's member key; MUST equal the descriptor's `owner_member_key`.
    pub member_public_key: PublicKey,
    /// Signed `MemberKeyRegistration`, purpose 1.
    pub registration: SignedJson,
    /// The creator's display profile.
    pub profile: NewProfile,
}

/// `community.create` response.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Created {
    /// The community.
    pub community_id: CommunityId,
    /// The creator's member id.
    pub member_id: MemberId,
    /// Initial cursors.
    pub cursors: Cursors,
}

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

/// `community.icon.get` (`{}`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct IconGet {}

/// `community.icon.get` response; the client checks `SHA3-256(icon)` against the descriptor.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Icon {
    /// PNG or WebP bytes, ≤ 49 152.
    #[serde(with = "crate::b64::bytes")]
    pub icon: Vec<u8>,
}

/// `community.rotations` (§8.1).
///
/// SPEC: `after` is written `u32` but `rotation_seq` is a `u64` (§4.6); `u64` is accepted.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Rotations {
    /// Return rotations with `rotation_seq` above this.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub after: Option<u64>,
    /// 1–4.
    pub limit: u32,
}

/// `community.rotations` response.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RotationPage {
    /// Signed rotations in chain order.
    pub rotations: Vec<SignedRotation>,
    /// The `after` for the next page.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next: Option<u64>,
}

/// `community.update` (§8.1): host-managed profile fields only.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Update {
    /// `null` clears.
    #[serde(default, skip_serializing_if = "Patch::is_keep")]
    pub system_channel_id: Patch<ChannelId>,
    /// 0–21 600; not nullable.
    #[serde(default, skip_serializing_if = "Patch::is_keep")]
    pub default_slowmode_s: Patch<u32>,
}

/// `community.update` response.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProfileResponse {
    /// The updated profile.
    pub profile: CommunityProfile,
}

/// `community.descriptor.publish` (§8.1). Owner only; larger envelope limit (§12).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DescriptorPublish {
    /// The new signed descriptor (revision > current).
    pub descriptor: SignedJson,
    /// The new signed delegation; omitted (or `null`) when unchanged.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub delegation: Option<SignedJson>,
    /// The icon bytes, when the descriptor's icon hash changed.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        with = "check::opt_bytes"
    )]
    pub icon: Option<Vec<u8>>,
}

/// `community.descriptor.publish` response.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Published {
    /// The accepted revision.
    pub revision: u64,
}

/// `community.leave` (`{}`). The owner cannot leave (engine: `CONFLICT`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Leave {}
