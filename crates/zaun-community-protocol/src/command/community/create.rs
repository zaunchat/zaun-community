//! `community.create` (§8.1).

use serde::{Deserialize, Serialize};

use crate::command::object::{Cursors, NewProfile};
use crate::command::{BodyError, Validate};
use crate::ids::{CommunityId, MemberId};
use crate::json::SignedJson;
use crate::keys::PublicKey;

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

impl Validate for Create {
    fn validate(&self) -> Result<(), BodyError> {
        self.profile.check()
    }
}
