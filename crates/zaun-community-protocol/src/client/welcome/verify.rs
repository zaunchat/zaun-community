//! Verifying `session.welcome` against the configured host and community (§6.2).

use serde_json::{Map, Value};

use super::Dialled;
use crate::client::{ExpectedHost, WelcomeError};
use crate::command::object::Binding;
use crate::command::session::{HostAttachments, Welcome};
use crate::crypto;
use crate::envelope::VersionRange;
use crate::ids::{Challenge, CommunityId, HostId, Incarnation, Nonce};
use crate::json::SignedJson;
use crate::keys::PublicKey;
use crate::signed::{
    AcceptedState, HostSessionProof, Scopes, SignedRootRotation, ValidPair, validate_pair,
};

/// A welcome that passed every check. Everything in it comes from verified signed objects
/// or was compared with them.
#[derive(Debug, Clone)]
pub struct VerifiedWelcome {
    /// The negotiated version.
    pub version: u16,
    /// The host's id (derives from `host_public_key`).
    pub host_id: HostId,
    /// The host's key, as pinned by the configuration.
    pub host_public_key: PublicKey,
    /// The challenge to sign into a `MemberKeyRegistration` (§4.4), from the decoded proof.
    pub host_challenge: Challenge,
    /// The host database's incarnation (§6.3).
    pub incarnation: Incarnation,
    /// Capabilities both sides support.
    pub capabilities: Vec<String>,
    /// Effective limits (§12); the keys are not defined by the specification.
    pub limits: Map<String, Value>,
    /// The connection's binding, if bound.
    pub binding: Option<Binding>,
    /// The verified descriptor and delegation, when a community was named. Persist
    /// [`ValidPair::state`] for anti-rollback (§4.3 rule 5).
    pub community: Option<ValidPair>,
    /// What the host accepts as attachments; `None` when it takes none.
    pub attachments: Option<HostAttachments>,
    /// How the host runs voice (§6.2, §8.12); `None` when voice is off.
    pub voice: Option<crate::command::session::HostVoice>,
}

/// What the welcome is checked against.
#[derive(Debug)]
pub(in crate::client) struct Expectation<'a> {
    /// The pair the hello named as held, used when the welcome leaves it out.
    pub(in crate::client) held: Option<&'a (SignedJson, SignedJson)>,
    pub(in crate::client) nonce: &'a Nonce,
    pub(in crate::client) offered: VersionRange,
    pub(in crate::client) host: &'a ExpectedHost,
    /// The address the session reached the host at.
    pub(in crate::client) dialled: &'a Dialled,
    pub(in crate::client) community: Option<CommunityId>,
    pub(in crate::client) accepted: Option<&'a AcceptedState>,
    pub(in crate::client) rotations: &'a [SignedRootRotation],
    pub(in crate::client) now_ms: u64,
}

/// Checks, in order: version, host identity (pinned by the caller, since the proof only
/// shows possession of the key in the welcome), the binding, the descriptor/delegation pair
/// (§4.3), its authorisation of this host and the dialled address (§4.2), then the session
/// proof (§4.5).
///
/// # Errors
/// The first failing check.
pub(in crate::client) fn verify(
    welcome: Welcome,
    exp: &Expectation<'_>,
) -> Result<VerifiedWelcome, WelcomeError> {
    if !exp.offered.contains(welcome.version) {
        return Err(WelcomeError::Version {
            version: welcome.version,
            offered: exp.offered,
        });
    }
    let key = &welcome.host_public_key;
    if crypto::host_id(key) != welcome.host_id {
        return Err(WelcomeError::HostId);
    }
    if !exp.host.matches(key) {
        return Err(WelcomeError::Host);
    }
    let bound = welcome.binding.map(|b| b.community_id);
    if let (Some(expected), Some(bound)) = (exp.community, bound)
        && expected != bound
    {
        return Err(WelcomeError::Binding);
    }
    let target = exp.community.or(bound);
    let pair = match target {
        Some(community) => Some(verify_pair(&welcome, community, exp)?),
        None => None,
    };
    // §4.2 field 5: a host proven for a community is reached at one of its delegated
    // addresses, or it may be a relay; nothing secret goes out before this holds.
    if let Some(p) = &pair
        && !exp
            .dialled
            .delegated(&p.delegation().object().host_addresses)
    {
        return Err(WelcomeError::HostAddressNotDelegated);
    }
    let proof = HostSessionProof::verify_for_client(&welcome.proof, key, exp.nonce, pair.as_ref())?;
    let proof = proof.object();
    if target.is_some() && proof.community_id != target {
        return Err(WelcomeError::MissingCommunity);
    }
    if proof.host_challenge != welcome.host_challenge {
        return Err(WelcomeError::Challenge);
    }
    Ok(VerifiedWelcome {
        version: welcome.version,
        host_id: welcome.host_id,
        host_challenge: proof.host_challenge,
        incarnation: welcome.incarnation,
        host_public_key: welcome.host_public_key,
        capabilities: welcome.capabilities,
        limits: welcome.limits,
        binding: welcome.binding,
        community: pair,
        attachments: welcome.attachments,
        voice: welcome.voice,
    })
}

fn verify_pair(
    welcome: &Welcome,
    community: CommunityId,
    exp: &Expectation<'_>,
) -> Result<ValidPair, WelcomeError> {
    // §6.2: a welcome without the pair the hello named means that pair, which is then checked
    // exactly as if the host had sent it; the proof below still has to name this community
    // and the pair's delegation epoch.
    let (descriptor, delegation) = match (&welcome.descriptor, &welcome.delegation, exp.held) {
        (Some(d), Some(g), _) => (d, g),
        (None, None, Some((d, g))) => (d, g),
        _ => return Err(WelcomeError::MissingCommunity),
    };
    let rotations = super::chain::complete(&descriptor.bytes, exp.rotations)?;
    let pair = validate_pair(
        &community,
        descriptor,
        delegation,
        &rotations,
        exp.accepted,
        exp.now_ms,
    )?;
    let d = pair.delegation().object();
    let authorised = d.host_id == welcome.host_id
        && d.host_public_key == welcome.host_public_key
        && d.grants(Scopes::OPERATE);
    if authorised {
        Ok(pair)
    } else {
        Err(WelcomeError::Delegation)
    }
}
