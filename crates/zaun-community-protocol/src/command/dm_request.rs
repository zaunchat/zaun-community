//! Direct-message requests between members (ADR-0025, specification §8.15.1).
//!
//! A member asks another member of the community for a direct message. Nothing about either
//! person's SimpleX connection crosses the host until the recipient accepts: then the
//! recipient's one-time SimpleX invitation link goes to the requester sealed to the request's
//! key ([`crate::crypto::dm_link`]), and the two become an ordinary SimpleX contact, outside
//! the community. The host stores the request (who asked whom, the note, the key and the
//! signature) until it is answered or expires; the link reaches the requester's event stream
//! sealed, and the host can neither read nor use it.

use crate::crypto::dm_link::{DM_KEM_PUBLIC_LEN, DM_SEALED_LINK_MAX, DM_SEALED_OVERHEAD};
use crate::ids::DmRequestId;
use crate::keys::SIGNATURE_LEN;
use crate::limits::check_bio;
use crate::prelude::*;

use super::object::Opaque;

/// `dm.request.send`: asks `member_id` for a direct message.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Send {
    /// The member asked (a person, not a bot, not the actor).
    pub member_id: MemberId,
    /// A short note shown with the request (the bio's rules).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    /// The request's one-time X-Wing public key, [`DM_KEM_PUBLIC_LEN`] bytes.
    pub kem_pk: Opaque,
    /// The actor's member-key signature over the request (ctx `zaun/v1/dm-request`).
    pub sig: Opaque,
}

/// `dm.request.accept`: answers a request made to the actor with a sealed link.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Accept {
    /// The request.
    pub request_id: DmRequestId,
    /// The recipient's one-time SimpleX link, sealed to the request's key and signed
    /// (ctx `zaun/v1/dm-link`); at most [`DM_SEALED_LINK_MAX`] bytes.
    pub sealed_link: Opaque,
}

/// `dm.request.decline`: declines a request made to the actor. The requester is not told; the
/// request reads as pending to it until it expires.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Decline {
    /// The request.
    pub request_id: DmRequestId,
    /// Also block the requester's requests in this community.
    #[serde(default)]
    pub block: bool,
}

/// `dm.request.cancel`: withdraws a request the actor made.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Cancel {
    /// The request.
    pub request_id: DmRequestId,
}

/// `dm.request.list`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct List {}

/// `dm.request.list` response: the actor's pending requests, newest first.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Requests {
    /// Made to the actor and not yet answered.
    pub incoming: Vec<DmRequest>,
    /// Made by the actor and not yet accepted, cancelled or expired (a declined one stays
    /// here until it expires).
    pub outgoing: Vec<DmRequest>,
}

/// `dm.block.list`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct BlockList {}

/// `dm.block.list` response.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Blocks {
    /// Members whose requests the actor blocked in this community.
    pub member_ids: Vec<MemberId>,
}

/// `dm.block.remove`: takes a member off the actor's block list.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct BlockRemove {
    /// The member.
    pub member_id: MemberId,
}

/// A pending direct-message request, as its two members see it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DmRequest {
    /// Host-assigned id.
    pub request_id: DmRequestId,
    /// The requester.
    pub from: MemberId,
    /// The recipient.
    pub to: MemberId,
    /// The requester's note.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    /// The request's X-Wing public key.
    pub kem_pk: Opaque,
    /// The requester's signature.
    pub sig: Opaque,
    /// The requester's member public key, as the host registered it: the recipient checks
    /// the signature with it and compares it with the key it has seen for that member.
    pub from_key: Opaque,
    /// When the request was made, ms.
    pub created_at: u64,
    /// When the host forgets it, ms.
    pub expires_at: u64,
}

fn opaque_len(field: &str, v: &Opaque, min: usize, max: usize) -> Result<(), BodyError> {
    if v.len() < min {
        return Err(BodyError::bad(field, "too short"));
    }
    if v.len() > max {
        return Err(BodyError::too_large(field, max));
    }
    Ok(())
}

impl Validate for Send {
    fn validate(&self) -> Result<(), BodyError> {
        if let Some(note) = &self.note {
            check_bio(note).map_err(|why| BodyError::bad("note", why))?;
        }
        opaque_len("kem_pk", &self.kem_pk, DM_KEM_PUBLIC_LEN, DM_KEM_PUBLIC_LEN)?;
        opaque_len("sig", &self.sig, SIGNATURE_LEN, SIGNATURE_LEN)
    }
}

impl Validate for Accept {
    fn validate(&self) -> Result<(), BodyError> {
        opaque_len(
            "sealed_link",
            &self.sealed_link,
            DM_SEALED_OVERHEAD + 1,
            DM_SEALED_LINK_MAX,
        )
    }
}

macro_rules! no_checks {
    ($($t:ty),*) => {
        $(impl Validate for $t {
            fn validate(&self) -> Result<(), BodyError> {
                Ok(())
            }
        })*
    };
}
no_checks!(Decline, Cancel, List, BlockList, BlockRemove);
