//! `HostSessionProof` (specification §4.5, ctx `zaun/v1/host-session`).

use super::error::SessionProofError;
use super::fields::{Rule, decode_checked, encode_checked, ensure};
use super::object::{FORMAT_V1, Signed, SignedObject, read_format};
use super::validity::ValidPair;
use crate::crypto::{self, Context};
use crate::encoding::{Decode, DecodeError, Encode, EncodeError, Reader, Writer};
use crate::ids::{Challenge, CommunityId, HostId, Nonce};
use crate::json::SignedJson;
use crate::keys::PublicKey;

/// The host's proof of key possession in `session.welcome`. Signed by the host key.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HostSessionProof {
    /// 2: the host.
    pub host_id: HostId,
    /// 3: from `session.hello`.
    pub client_nonce: Nonce,
    /// 4: the challenge sent in this welcome.
    pub host_challenge: Challenge,
    /// 5: the bound or requested community.
    pub community_id: Option<CommunityId>,
    /// 6: the epoch the host operates under for field 5.
    pub delegation_epoch: Option<u64>,
    /// 7: ms since the epoch.
    pub issued_at: u64,
}

impl HostSessionProof {
    /// §4.5: field 6 is "some exactly when field 5 is some".
    fn rules(&self) -> Rule {
        ensure(
            self.community_id.is_some() == self.delegation_epoch.is_some(),
            "delegation_epoch",
        )
    }
}

impl Encode for HostSessionProof {
    fn encode(&self, w: &mut Writer) -> Result<(), EncodeError> {
        encode_checked(self.rules())?;
        w.u8(FORMAT_V1);
        w.put(&self.host_id)?;
        w.put(&self.client_nonce)?;
        w.put(&self.host_challenge)?;
        w.option(self.community_id.as_ref(), Writer::put)?;
        w.option(self.delegation_epoch.as_ref(), Writer::put)?;
        w.u64(self.issued_at);
        Ok(())
    }
}

impl Decode for HostSessionProof {
    fn decode(r: &mut Reader<'_>) -> Result<Self, DecodeError> {
        read_format(r)?;
        let value = Self {
            host_id: r.get()?,
            client_nonce: r.get()?,
            host_challenge: r.get()?,
            community_id: r.option(Reader::get)?,
            delegation_epoch: r.option(Reader::get)?,
            issued_at: r.u64()?,
        };
        decode_checked(value, Self::rules)
    }
}

impl SignedObject for HostSessionProof {
    const CONTEXT: Context = Context::HostSession;
}

impl HostSessionProof {
    /// The client's check (§4.5): verifies under `host_public_key`, requires `host_id` to
    /// derive from it and `client_nonce` to be the client's fresh nonce. When a community is
    /// named, `pair` must be a (descriptor, delegation) pair already validated by
    /// [`super::validate_pair`] for that community, delegating to this `host_id` under this
    /// epoch; its `min_suite` then applies to the proof's signature.
    ///
    /// # Errors
    /// [`SessionProofError`] for a bad signature, encoding or mismatch.
    pub fn verify_for_client(
        signed: &SignedJson,
        host_public_key: &PublicKey,
        client_nonce: &Nonce,
        pair: Option<&ValidPair>,
    ) -> Result<Signed<Self>, SessionProofError> {
        let min_suite = pair.map_or(1, |pair| pair.state().min_suite);
        let signed = Signed::<Self>::from_json(signed, host_public_key, min_suite)?;
        let proof = signed.object();
        if proof.host_id != crypto::host_id(host_public_key) {
            return Err(SessionProofError::HostId);
        }
        if proof.client_nonce != *client_nonce {
            return Err(SessionProofError::Nonce);
        }
        // Fields 5 and 6 come together: the decoder refuses one without the other (§4.5).
        let (Some(community), Some(epoch)) = (proof.community_id, proof.delegation_epoch) else {
            return Ok(signed);
        };
        let pair = pair.ok_or(SessionProofError::MissingPair)?;
        let delegation = pair.delegation().object();
        let matches = pair.descriptor().object().community_id == community
            && delegation.host_id == proof.host_id
            && delegation.host_public_key == *host_public_key
            && delegation.epoch == epoch;
        if matches {
            Ok(signed)
        } else {
            Err(SessionProofError::PairMismatch)
        }
    }
}
