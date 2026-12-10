//! `community.get` (§8.1).

use crate::prelude::*;

use crate::command::object::CommunityProfile;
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
    /// Admitted members: `probation`, `active` and `suspended` (not `pending`, left or
    /// banned), bots included. Absent from hosts before zaun-host 0.10.0.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub member_count: Option<u32>,
    /// The descriptor's community id, decoded for clients that cannot decode it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub community_id: Option<CommunityId>,
    /// The signed descriptor's name, decoded for clients that cannot decode it (it is the
    /// descriptor's, which stays the authority).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// The descriptor's description.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    /// The descriptor's icon: the SHA3-256 of its bytes, base64url.
    #[serde(default, skip_serializing_if = "Option::is_none", with = "opt_hash")]
    pub icon: Option<[u8; 32]>,
    /// The descriptor's language tags.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub languages: Vec<String>,
    /// The descriptor's topic tags.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub categories: Vec<String>,
    /// The descriptor's rules.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub rules: Vec<String>,
}

/// An optional 32-byte hash as base64url text.
mod opt_hash {
    use serde::{Deserialize, Deserializer, Serializer, de::Error as _};

    #[allow(clippy::ref_option)]
    pub(super) fn serialize<S: Serializer>(v: &Option<[u8; 32]>, s: S) -> Result<S::Ok, S::Error> {
        match v {
            Some(h) => s.serialize_str(&crate::b64::encode(h)),
            None => s.serialize_none(),
        }
    }

    pub(super) fn deserialize<'de, D: Deserializer<'de>>(
        d: D,
    ) -> Result<Option<[u8; 32]>, D::Error> {
        Option::<String>::deserialize(d)?
            .map(|t| crate::b64::decode_array::<32>(&t).map_err(D::Error::custom))
            .transpose()
    }
}

impl Validate for Get {
    fn validate(&self) -> Result<(), BodyError> {
        Ok(())
    }
}
