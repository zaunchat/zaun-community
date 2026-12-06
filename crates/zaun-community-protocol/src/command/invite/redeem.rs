//! `invite.redeem` (§8.6).

use serde::{Deserialize, Serialize};

use crate::command::object::{Cursors, NewProfile};
use crate::command::{BodyError, Validate};
use crate::ids::{CommunityId, InviteSecret, MemberId};
use crate::json::SignedJson;
use crate::keys::PublicKey;
use crate::model::MembershipState;

/// `invite.redeem` (§8.6). Unbound; the envelope's `community_id` names the target.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Redeem {
    /// The secret from the link; redacted in `Debug`.
    pub invite_secret: InviteSecret,
    /// The joining member's key.
    pub member_public_key: PublicKey,
    /// Signed `MemberKeyRegistration`, purpose 2.
    pub registration: SignedJson,
    /// The joining member's display profile.
    pub profile: NewProfile,
}

/// `invite.redeem` and `membership.request` response (§8.6, §8.9: the same shape).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Admitted {
    /// The community the member joined or requested to join.
    pub community_id: CommunityId,
    /// The new member id.
    pub member_id: MemberId,
    /// `pending`, `probation` or `active`.
    pub state: MembershipState,
    /// Signed descriptor; absent when it is the one the session's welcome gave or confirmed
    /// (§6.2).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub descriptor: Option<SignedJson>,
    /// Signed delegation; absent with the descriptor.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub delegation: Option<SignedJson>,
    /// Initial cursors.
    pub cursors: Cursors,
}

impl Validate for Redeem {
    fn validate(&self) -> Result<(), BodyError> {
        self.profile.check()
    }
}
