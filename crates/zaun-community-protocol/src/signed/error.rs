//! Errors of signed objects and their validity rules.

use crate::crypto::{SignError, VerifyError};
use crate::encoding::{DecodeError, EncodeError};
use crate::keys::KeyEncodingError;

/// Signing, verifying, encoding or decoding one signed object failed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum SignedError {
    /// The object breaks a field rule or limit and cannot be encoded.
    #[error(transparent)]
    Encode(#[from] EncodeError),
    /// The verified bytes are not a canonical encoding of the expected type.
    #[error(transparent)]
    Decode(#[from] DecodeError),
    /// The signature does not verify (checked before decoding).
    #[error(transparent)]
    Signature(#[from] VerifyError),
    /// The signature bytes are not a valid `Signature` encoding.
    #[error(transparent)]
    SignatureEncoding(#[from] KeyEncodingError),
    /// Signing failed.
    #[error(transparent)]
    Sign(#[from] SignError),
}

/// The rotation chain does not verify (specification §4.6). `index` is 1-based.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum RotationError {
    /// The genesis key and commitment do not derive the community id, or the genesis key
    /// commits to itself.
    #[error("the genesis key and commitment do not derive the community id")]
    Genesis,
    /// A rotation's `new_root` is not the key the commitment in force names (pre-rotation):
    /// whoever signed it does not hold the recovery key.
    #[error("rotation {0}: new_root does not match the commitment in force")]
    Commitment(u64),
    /// A rotation's encoding or one of its signatures is invalid.
    #[error("rotation {index}: {error}")]
    Signed {
        /// Position in the chain.
        index: u64,
        /// The failure.
        error: SignedError,
    },
    /// A rotation names another community.
    #[error("rotation {0} names another community")]
    Community(u64),
    /// `rotation_seq` is not the rotation's position.
    #[error("rotation {0} has the wrong rotation_seq")]
    Sequence(u64),
    /// `old_root` is not the previous key of the chain.
    #[error("rotation {0} does not continue the chain")]
    OldRoot(u64),
    /// `new_root`'s suite is below the previous key's.
    #[error("rotation {0} downgrades the suite")]
    SuiteDowngrade(u64),
    /// `new_root` is a key the chain already had.
    #[error("rotation {0} returns to an earlier root key")]
    RepeatedKey(u64),
    /// More rotations than `rotation_seq` can number.
    #[error("rotation chain too long")]
    TooLong,
}

/// A (descriptor, delegation) pair is not valid (specification §4.3).
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum ValidityError {
    /// Rule 1: the rotation chain does not verify.
    #[error(transparent)]
    Chain(#[from] RotationError),
    /// Rule 1: the descriptor does not verify or decode.
    #[error("descriptor: {0}")]
    Descriptor(SignedError),
    /// Rule 1: `community_id` is not the expected community.
    #[error("descriptor names another community")]
    Community,
    /// Rule 1: `root_public_key` is not the chain's last key.
    #[error("descriptor root key is not the chain's last key")]
    RootKey,
    /// Rule 1: the descriptor's latest rotation is not the chain's last rotation.
    #[error("descriptor rotation does not match the chain")]
    EmbeddedRotation,
    /// Rule 1: the descriptor's `next_root_hash` is not the chain's commitment in force.
    #[error("descriptor next_root_hash is not the commitment in force")]
    NextRootHash,
    /// §3.3: the root key's suite is below the descriptor's `min_suite`.
    #[error("root key suite below min_suite")]
    SuiteBelowMinimum,
    /// Rule 2: the descriptor authorises no host (suspended).
    #[error("no host is delegated")]
    NoDelegation,
    /// Rule 2: `SHA3-256(delegation.bytes)` differs from `delegation_hash`.
    #[error("delegation hash mismatch")]
    DelegationHash,
    /// Rule 3: the delegation does not verify or decode.
    #[error("delegation: {0}")]
    Delegation(SignedError),
    /// Rule 2: the delegation epoch differs from the reference.
    #[error("delegation epoch mismatch")]
    DelegationEpoch,
    /// Rule 3: the delegation names another community.
    #[error("delegation names another community")]
    DelegationCommunity,
    /// Rule 4: `now < not_before − 5 min`.
    #[error("delegation not yet valid")]
    NotYetValid,
    /// Rule 4: `now > expires_at + 5 min`.
    #[error("delegation expired")]
    Expired,
    /// Rule 5: a lower descriptor revision than accepted.
    #[error("descriptor revision rollback")]
    RevisionRollback,
    /// Rule 5: an equal revision with different bytes.
    #[error("descriptor revision conflict")]
    RevisionConflict,
    /// Rule 5: a lower delegation epoch than accepted.
    #[error("delegation epoch rollback")]
    EpochRollback,
    /// Rule 5: an equal epoch with another `delegation_hash`.
    #[error("delegation epoch conflict")]
    EpochConflict,
    /// Rule 5: a shorter rotation chain than accepted.
    #[error("rotation chain rollback")]
    ChainRollback,
    /// Rule 5 (extended): the chain does not pass through the accepted root key.
    #[error("rotation chain forks from the accepted root key")]
    RootKeyFork,
    /// Rule 5 (extended): the chain's commitment at the accepted `rotation_seq` is not the
    /// accepted one: the key in force re-signed its rotation to commit to another key.
    #[error("rotation chain forks from the accepted commitment")]
    CommitmentFork,
    /// Rule 5: a lower `min_suite` than accepted.
    #[error("min_suite rollback")]
    MinSuiteRollback,
}

/// An `ExportApproval` does not approve this import (specification §4.10).
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum ApprovalError {
    /// It does not verify under the current root key, or does not decode.
    #[error(transparent)]
    Signed(#[from] SignedError),
    /// It names another community.
    #[error("the approval names another community")]
    Community,
    /// It approves another bundle (another manifest hash).
    #[error("the approval is for another bundle")]
    Manifest,
}

/// A `MemberKeyRegistration` is not acceptable to the host (specification §4.4).
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum RegistrationError {
    /// The registration does not verify under the command's member key, or does not decode.
    #[error(transparent)]
    Signed(#[from] SignedError),
    /// `member_public_key` differs from the command's key.
    #[error("member key mismatch")]
    MemberKey,
    /// The purpose differs from the command's.
    #[error("purpose mismatch")]
    Purpose,
    /// `community_id` differs from the command's.
    #[error("community mismatch")]
    Community,
    /// `host_id` is not this host.
    #[error("host mismatch")]
    Host,
    /// `host_challenge` is not the connection's current challenge.
    #[error("challenge mismatch")]
    Challenge,
}

/// A `HostSessionProof` is not acceptable to the client (specification §4.5).
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum SessionProofError {
    /// The proof does not verify under the host key, or does not decode.
    #[error(transparent)]
    Signed(#[from] SignedError),
    /// `host_id` does not derive from the host key.
    #[error("host id mismatch")]
    HostId,
    /// `client_nonce` is not the client's fresh nonce.
    #[error("nonce mismatch")]
    Nonce,
    /// A community is named but no valid pair was presented.
    #[error("no valid descriptor and delegation")]
    MissingPair,
    /// The valid pair is for another community, host or epoch.
    #[error("descriptor and delegation do not match the proof")]
    PairMismatch,
}
