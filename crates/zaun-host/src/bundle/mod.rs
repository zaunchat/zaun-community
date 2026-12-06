//! The `zaun-export/v1` bundle file: the engine's records, encrypted at rest (ADR-0013).
//!
//! ```text
//! file    := header ‖ record*
//! header  := "ZAUNEXP1" ‖ kdf u8 (0x01 = Argon2id v1.3) ‖ m_cost_kib u32 ‖ t_cost u32 ‖
//!            p_cost u32 ‖ salt [16]
//! record  := len u32 ‖ nonce [24] ‖ XChaCha20-Poly1305(key, nonce, plaintext,
//!            aad = header ‖ index u64 ‖ last u8)
//! key     := Argon2id(passphrase, salt, m_cost, t_cost, p_cost) → 32 bytes   (RFC 9106)
//! ```
//!
//! Integers are big-endian. Each record has a fresh random nonce. The associated data binds
//! every record to this file's header (and so its salt), to its position, and to whether it
//! is the last one: records cannot be moved between files, reordered, dropped or appended
//! without the decryption failing, and a file cut short has no last record. Only the final
//! record is the manifest. Nothing here is new cryptography: Argon2id and XChaCha20-Poly1305
//! are the RustCrypto crates `simplex-client` already uses, used as their documentation says.

mod format;
mod opener;
mod sealer;
#[cfg(test)]
mod tests;

pub use format::{BundleError, Costs, DEFAULT_COSTS, PASSPHRASE_MIN};
pub use opener::Opener;
pub use sealer::Sealer;
