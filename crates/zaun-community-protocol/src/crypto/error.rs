//! Signing and verification errors.

use crate::ids::RngError;

/// Signing failed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum SignError {
    /// The OS CSPRNG failed while drawing the hedging randomness.
    #[error(transparent)]
    Rng(#[from] RngError),
    /// The context is longer than 255 bytes (never for a [`super::Context`]).
    #[error("context longer than 255 bytes")]
    ContextTooLong,
    /// ML-DSA signing failed (deterministic variant only; FIPS 204 rejection-sampling bound).
    #[error("ML-DSA signing failed")]
    MlDsa,
}

/// Verification failed. Callers map every variant to `INVALID_SIGNATURE`; the variants exist
/// for tests and diagnostics only.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum VerifyError {
    /// The key's and the signature's suite bytes differ (§3.3 step 1).
    #[error("signature suite {sig} differs from key suite {key}")]
    SuiteMismatch {
        /// The key's suite byte.
        key: u8,
        /// The signature's suite byte.
        sig: u8,
    },
    /// The suite is below the community's `min_suite` (§3.3 step 1, downgrade protection).
    #[error("suite {suite} is below the minimum suite {min_suite}")]
    SuiteBelowMinimum {
        /// The signature's suite byte.
        suite: u8,
        /// The required minimum.
        min_suite: u8,
    },
    /// The context is longer than 255 bytes.
    #[error("context longer than 255 bytes")]
    ContextTooLong,
    /// The raw key or signature components have the wrong length.
    #[error("malformed key or signature components")]
    Malformed,
    /// The ML-DSA-65 component did not verify (§3.3 step 3).
    #[error("ML-DSA-65 component did not verify")]
    MlDsa,
    /// The Ed25519 component did not verify strictly (§3.3 step 4).
    #[error("Ed25519 component did not verify")]
    Ed25519,
}
