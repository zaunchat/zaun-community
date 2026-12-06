//! Taking over an imported community (ADR-0013, migration.md "Authorizing a replacement
//! host"): the descriptor in force must delegate to this host, and the bundle's signer must
//! be a host the community's root delegated to.

use rusqlite::Connection;
use zaun_community_protocol::ids::CommunityId;
use zaun_community_protocol::json::SignedJson;
use zaun_community_protocol::keys::{PublicKey, Signature};
use zaun_community_protocol::signed::{
    HostDelegation, Signed, ValidPair, claimed_embedded_rotation, validate_pair,
};

use crate::repo::communities;
use crate::service::community_admin::checks::{accepted_state, icon, operates, owner_of, record};
use crate::service::{HostInfo, ServiceError};
use crate::{repo::communities::admin as store, service::community_admin::chain};

/// Why an imported community cannot be taken over.
#[derive(Debug, thiserror::Error)]
pub enum AdoptError {
    /// The descriptor and delegation are not valid (§4.3), or older than the bundle's.
    #[error("the descriptor or delegation is not valid: {0}")]
    Invalid(String),
    /// They are valid but do not let this host operate the community.
    #[error("the descriptor in force does not delegate the community to this host")]
    NotDelegatedHere,
    /// The bundle's signer is not a host the community's root ever delegated to.
    #[error("the bundle was not signed by a host the community's root delegated to")]
    ExporterNotDelegated,
    /// The descriptor's owner or icon does not match the imported state.
    #[error("the descriptor does not match the imported state: {0}")]
    Mismatch(&'static str),
    /// A storage error or corrupt stored state.
    #[error("internal error: {0}")]
    Internal(String),
}

impl From<ServiceError> for AdoptError {
    fn from(e: ServiceError) -> Self {
        match e {
            ServiceError::Reply(body) => {
                Self::Internal(format!("{:?}: {}", body.code, body.message))
            }
            ServiceError::Internal(text) => Self::Internal(text),
        }
    }
}

impl From<rusqlite::Error> for AdoptError {
    fn from(e: rusqlite::Error) -> Self {
        Self::Internal(e.to_string())
    }
}

/// What the community runs under after the takeover.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Adopted {
    /// The descriptor revision in force.
    pub revision: u64,
    /// The delegation epoch in force.
    pub epoch: u64,
    /// The `min_suite` of the descriptor in force: every signature of the community, the
    /// bundle's manifest and export approval included, must meet it (§3.3).
    pub min_suite: u8,
    /// The root key of the descriptor in force: the bundle's export approval must be signed
    /// by it (§4.10).
    pub root: PublicKey,
}

/// Checks the imported rows of `c` and makes this host its operator.
///
/// `authority` is the owner's newer pair (descriptor and delegation) when the bundle does not
/// already carry the one naming this host. It must be valid against the bundle's stored state
/// (§4.3, anti-rollback included). `exporter` is the key that signed the bundle's manifest.
///
/// # Errors
/// [`AdoptError`].
pub(crate) fn adopt(
    tx: &Connection,
    host: &HostInfo,
    c: CommunityId,
    exporter: &PublicKey,
    authority: Option<(&SignedJson, &SignedJson)>,
    now: u64,
) -> Result<Adopted, AdoptError> {
    let rec =
        communities::get(tx, c)?.ok_or(AdoptError::Mismatch("the bundle has no community row"))?;
    let current = chain::decode(&rec.descriptor)?;
    let mut links = chain::stored(tx, c)?;
    let stored = (
        SignedJson {
            bytes: rec.descriptor.clone(),
            sig: rec.descriptor_sig.clone(),
        },
        SignedJson {
            bytes: rec.delegation.clone(),
            sig: rec.delegation_sig.clone(),
        },
    );
    let invalid = |e: &dyn std::fmt::Display| AdoptError::Invalid(e.to_string());
    let pair: ValidPair = match authority {
        Some((descriptor, delegation)) => {
            let state = accepted_state(&rec, &current, &links);
            // §3.6: only field 7 is read before verification, to extend the candidate chain.
            if let Ok(Some(link)) = claimed_embedded_rotation(&descriptor.bytes)
                && links.last().map(|l| &l.bytes) != Some(&link.bytes)
            {
                links.push(link);
            }
            validate_pair(&c, descriptor, delegation, &links, Some(&state), now)
                .map_err(|e| invalid(&e))?
        }
        None => {
            validate_pair(&c, &stored.0, &stored.1, &links, None, now).map_err(|e| invalid(&e))?
        }
    };
    let g = pair.delegation().object();
    if !operates(host, g) {
        return Err(AdoptError::NotDelegatedHere);
    }
    if !signed_by_a_delegate(tx, c, &pair, exporter)? {
        return Err(AdoptError::ExporterNotDelegated);
    }
    let d = pair.descriptor().object();
    let owner = owner_of(tx, c, d).map_err(|_| AdoptError::Mismatch("owner_member_key"))?;
    icon(tx, c, d.icon, None).map_err(|_| AdoptError::Mismatch("icon"))?;
    let new = record(
        &rec,
        pair.descriptor(),
        Some(pair.delegation()),
        owner,
        true,
    );
    store::replace(tx, c, &new)?;
    // A recovery (§4.6) may carry a lower revision than the bundle's row, so "new" is
    // decided by the bytes, not by the revision order.
    if pair.descriptor().bytes() == rec.descriptor.as_slice() {
        communities::insert_delegation(tx, c, &new, now)?;
    } else if store::has_revision(tx, c, d.revision)? {
        return Err(AdoptError::Mismatch("revision already stored"));
    } else {
        communities::insert_history(tx, c, &new, now)?;
    }
    Ok(Adopted {
        revision: d.revision,
        epoch: g.epoch,
        min_suite: d.min_suite,
        root: pair.chain().key().clone(),
    })
}

/// Whether `exporter` is the host key of a delegation (stored in the bundle, or the one in
/// force) signed by one of the community's root keys, with an epoch no later than the one in
/// force.
fn signed_by_a_delegate(
    tx: &Connection,
    c: CommunityId,
    pair: &ValidPair,
    exporter: &PublicKey,
) -> Result<bool, AdoptError> {
    let in_force = pair.delegation().object();
    if in_force.host_public_key == *exporter {
        return Ok(true);
    }
    let min_suite = pair.descriptor().object().min_suite;
    // Every root key of the verified chain, genesis to current.
    let roots = pair.chain().keys();
    for (epoch, bytes, sig) in communities::delegations(tx, c)? {
        if epoch > in_force.epoch {
            continue;
        }
        let Ok(sig) = Signature::from_bytes(&sig) else {
            continue;
        };
        let verified = roots.iter().find_map(|root| {
            Signed::<HostDelegation>::verify_and_decode(&bytes, &sig, root, min_suite).ok()
        });
        if let Some(g) = verified
            && g.object().community_id == c
            && g.object().epoch == epoch
            && g.object().host_public_key == *exporter
        {
            return Ok(true);
        }
    }
    Ok(false)
}
