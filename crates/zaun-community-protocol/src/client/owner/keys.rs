//! The community's root and recovery keys.

use crate::crypto::SecretKey;
use crate::ids::RngError;

/// Generates a fresh root key (§3.2): the community's identity. Store it sealed.
///
/// # Errors
/// [`RngError`] when the OS CSPRNG fails.
pub fn generate_root_key() -> Result<SecretKey, RngError> {
    SecretKey::generate()
}

/// Generates a fresh recovery key: the next root key, committed to by
/// `next_root_hash` (§4.6) and, at genesis, by the community id. Export it to offline
/// storage and keep it apart from the root key: rotating with it is the only way to replace
/// a lost or stolen root key.
///
/// # Errors
/// [`RngError`] when the OS CSPRNG fails.
pub fn generate_recovery_key() -> Result<SecretKey, RngError> {
    SecretKey::generate()
}
