//! RFC 10073 composite signatures, suite 1 `id-MLDSA65-Ed25519-SHA512` (specification §2,
//! §3.2–3.5, ADR-0011).
//!
//! ```text
//! M'       = Prefix ‖ Label ‖ len(ctx) u8 ‖ ctx ‖ SHA-512(M)
//! mldsaSig = ML-DSA-65.Sign(mldsaSK, M', ctx = Label)      (FIPS 204 pure, hedged)
//! edSig    = Ed25519.Sign(edSK, M')
//! ```
//!
//! A signature is valid only when **both** components verify (Ed25519 strictly). The `ctx` is
//! this protocol's domain separation and is always supplied by the verifier ([`Context`]).

mod composite;
mod context;
pub mod dm_link;
mod error;
mod hash;
#[cfg(feature = "mls")]
pub mod mls;
mod rng;
mod secret;
pub mod voice;

pub use composite::{LABEL, PREFIX, message_prime, sign, sign_deterministic, verify, verify_raw};
pub use context::{Context, ContextStatus};
pub use error::{SignError, VerifyError};
pub use hash::{Sha3Hasher, community_id, content_hash, host_id, next_root_hash, publisher_id};
pub use secret::{SECRET_KEY_LEN, SecretKey};

#[cfg(test)]
mod tests;
