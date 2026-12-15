//! Encrypted channels (ADR-0023): MLS (RFC 9420) with one ciphersuite whose every primitive is
//! post-quantum or hybrid.
//!
//! ```text
//! ZAUN_256_XWING_AES256GCM_SHA512_MLDSA65ED25519 (0xF0A1, private use)
//!   KEM        X-Wing (ML-KEM-768 + X25519), HPKE KEM 0x647a
//!   KDF        HKDF-SHA512        AEAD  AES-256-GCM        hash  SHA-512
//!   signature  composite ML-DSA-65 + Ed25519 (RFC 10073), ctx zaun/v1/mls-leaf
//! ```
//!
//! The leaf signature key of a member is its member key: the composite public key the host
//! registered at join (§3.2), so an MLS leaf names exactly one member and the host cannot
//! substitute a key of its own without breaking a member signature.
//!
//! [`ZaunCrypto`] implements every primitive OpenMLS needs on the crates this workspace
//! already builds (`hpke`, `aes-gcm`, `hkdf`, `sha2`, `ml-dsa`, `ed25519-dalek`), so the same
//! code runs on the host and in a wasm32 client. Sans-IO: storage is the caller's.

mod body;
pub mod ds;
mod provider;
mod signer;
pub mod store;

pub use body::{
    FILE_KEY_LEN, FileSealError, SEALED_BODY_V1, SealedBody, SealedBodyError, SealedFile,
    open_file, seal_file,
};
pub use provider::{MlsProvider, ZaunCrypto, ZaunRand};
pub use signer::MemberSigner;

pub use openmls;
pub use openmls_memory_storage;
pub use openmls_traits;

use openmls_traits::types::{Ciphersuite, SignatureScheme};

/// The one ciphersuite of encrypted channels.
pub const CIPHERSUITE: Ciphersuite = Ciphersuite::ZAUN_256_XWING_AES256GCM_SHA512_MLDSA65ED25519;

/// The leaf signature scheme: composite ML-DSA-65 + Ed25519.
pub const SIGNATURE_SCHEME: SignatureScheme = SignatureScheme::MLDSA65_ED25519;

#[cfg(test)]
mod tests;
