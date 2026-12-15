//! The member key as an OpenMLS signer.

use std::fmt;

use openmls_traits::signatures::{Signer, SignerError};
use openmls_traits::types::SignatureScheme;

use super::SIGNATURE_SCHEME;
use crate::crypto::{Context, SecretKey, sign};

/// Signs MLS content with a member key under the context `zaun/v1/mls-leaf`. The leaf's
/// signature key is that member key's composite public key.
pub struct MemberSigner<'a>(&'a SecretKey);

impl<'a> MemberSigner<'a> {
    /// A signer for `key`.
    #[must_use]
    pub const fn new(key: &'a SecretKey) -> Self {
        Self(key)
    }
}

impl fmt::Debug for MemberSigner<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("MemberSigner(<redacted>)")
    }
}

impl Signer for MemberSigner<'_> {
    fn sign(&self, payload: &[u8]) -> Result<Vec<u8>, SignerError> {
        sign(self.0, Context::MlsLeaf, payload)
            .map(|s| s.as_bytes().to_vec())
            .map_err(|_| SignerError::SigningError)
    }

    fn signature_scheme(&self) -> SignatureScheme {
        SIGNATURE_SCHEME
    }
}
