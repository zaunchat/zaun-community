//! Host migration commands (specification §13 `migration.*`, migration.md, ADR-0013).

use serde::{Deserialize, Serialize};

use super::{BodyError, Validate};
use crate::json::SignedJson;
use crate::keys::PublicKey;

/// `migration.reauth`: on an unbound connection to the host that took the community over, a
/// member proves its existing member key and the connection binds to the same `MemberId`.
/// Responds with [`super::invite::Admitted`]. The envelope's `community_id` names the
/// community; the hello before it must name it too, so the challenge and proof cover it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Reauth {
    /// The member's existing key.
    pub member_public_key: PublicKey,
    /// Signed `MemberReauth` (ctx `zaun/v1/member-reauth`).
    pub reauth: SignedJson,
}

impl Validate for Reauth {
    fn validate(&self) -> Result<(), BodyError> {
        Ok(())
    }
}
