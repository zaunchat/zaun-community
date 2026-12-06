//! Client errors. None of them carries body text, so no secret can reach a log through them.

use crate::command::BodyError;
use crate::envelope::VersionRange;
use crate::framing::EncodeError;
use crate::ids::RngError;
use crate::signed::{SessionProofError, SignedError, ValidityError};

/// A command could not be prepared or the session refuses to send it.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ClientError {
    /// The body breaks a state-free rule (§12); nothing was sent.
    #[error("invalid body: {0}")]
    InvalidBody(BodyError),
    /// The body or envelope failed to serialise (never expected for this crate's types).
    #[error("serialisation failed")]
    Serialize,
    /// The envelope exceeds its size limit (§12) or cannot be framed (§5).
    #[error(transparent)]
    Frame(#[from] EncodeError),
    /// The envelope exceeds the command limit for its type (§12).
    #[error("envelope of {len} bytes exceeds the {limit}-byte limit")]
    TooLarge {
        /// Envelope length.
        len: usize,
        /// The limit for its type.
        limit: usize,
    },
    /// The OS random number generator failed.
    #[error(transparent)]
    Rng(#[from] RngError),
    /// No verified `session.welcome` yet: call [`super::Session::hello`] and wait (§6.2).
    #[error("the session has no verified welcome")]
    NotReady,
    /// The welcome failed verification; the session MUST NOT send commands (§6.2).
    #[error("the session failed verification: {0}")]
    Failed(WelcomeError),
    /// `community_id` differs from the session's binding (§7.1, `WRONG_COMMUNITY`).
    #[error("community differs from the session's binding")]
    WrongCommunity,
    /// [`super::Session::send_signal`] with a non-signal body, or `send` with a signal.
    #[error("{0} cannot be sent this way")]
    WrongKind(&'static str),
}

/// Why a `session.welcome` was rejected (§4.3, §4.5, §6.2).
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum WelcomeError {
    /// The welcome body is not a valid `session.welcome`.
    #[error("malformed welcome")]
    Malformed,
    /// The negotiated version is outside the range this client offered.
    #[error("negotiated version {version} outside {offered:?}")]
    Version {
        /// The host's choice.
        version: u16,
        /// The client's range.
        offered: VersionRange,
    },
    /// The host key or id is not the expected host.
    #[error("unexpected host")]
    Host,
    /// The welcome's `host_id` does not derive from its `host_public_key`.
    #[error("host id does not derive from the host key")]
    HostId,
    /// A community was expected but the welcome carries no descriptor, delegation or proof
    /// naming it.
    #[error("the host did not prove the expected community")]
    MissingCommunity,
    /// The welcome binds the connection to another community.
    #[error("binding names another community")]
    Binding,
    /// The descriptor/delegation pair is not valid (§4.3).
    #[error(transparent)]
    Pair(#[from] ValidityError),
    /// The delegation does not name this host or lacks `OPERATE` (§4.2).
    #[error("the delegation does not authorise this host")]
    Delegation,
    /// The address the client dialled is not one of the delegation's `host_addresses`
    /// (§4.2 field 5): another party relays the host, so no secret may go to it.
    #[error("the dialled address is not delegated to this host")]
    HostAddressNotDelegated,
    /// The rotation chain is longer than the client knows; fetch `community.rotations`.
    #[error("the rotation chain is incomplete")]
    ChainIncomplete,
    /// The host session proof failed (§4.5).
    #[error(transparent)]
    Proof(#[from] SessionProofError),
    /// The proof's challenge differs from the welcome's.
    #[error("challenge mismatch")]
    Challenge,
    /// The host answered `session.hello` with an error (for example `UNSUPPORTED_VERSION`).
    #[error("the host refused the hello")]
    Refused,
}

/// An owner or member object (descriptor, delegation, registration, body) could not be built.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum BuildError {
    /// The advertised host key does not derive the advertised `HostId`.
    #[error("host key does not derive the host id")]
    HostId,
    /// The signing key is not the descriptor's current root key.
    #[error("the key is not the current root key")]
    WrongRootKey,
    /// The member key is not the descriptor's `owner_member_key`.
    #[error("the member key is not the owner binding")]
    OwnerKey,
    /// The descriptor's `owner_member_key` is its root key: the two roles need two keys.
    #[error("the owner's member key is the root key")]
    OwnerIsRoot,
    /// A field breaks its rule, or signing failed.
    #[error(transparent)]
    Signed(#[from] SignedError),
    /// The command body breaks a state-free rule (§12).
    #[error("invalid body: {0}")]
    Body(BodyError),
    /// The key is not the recovery (next root) key the descriptor's `next_root_hash`
    /// commits to (§4.6).
    #[error("the key is not the committed recovery key")]
    WrongRecoveryKey,
    /// The OS CSPRNG failed while making a key.
    #[error("the OS random generator failed")]
    Rng,
}
