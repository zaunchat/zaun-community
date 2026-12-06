//! Secrets at rest in `host.db` (migration 0018): a hosted bot's member secret and the values
//! of its settings are sealed with XChaCha20-Poly1305 under a key derived from the host secret
//! (`secret.key`, [`HostSecret`](crate::HostSecret)), so a copy of `host.db` alone (a backup, a stolen disk
//! image) does not give them away.
//!
//! The key is `HKDF-SHA3-256(salt = "zaun/v1/at-rest", ikm = host secret, info =
//! "xchacha20poly1305")`. Hosts before `secret.key` derived it from the signing key; [`rekey`]
//! re-seals their values once ([`Writer::seal_secrets`](crate::db::Writer::seal_secrets)). A sealed
//! value is `0x01 ‖ nonce[24] ‖ ciphertext ‖ tag[16]` with a fresh random nonce; its associated
//! data binds it to its column, community, bot and setting key, so a value cannot be moved to
//! another row or column.
//!
//! The key rides on the connection as two SQL functions, registered by [`install`]:
//! `zaun_seal(column, community_id, bot_id, key, plaintext)` and
//! `zaun_unseal(column, community_id, bot_id, key, sealed)` (`NULL` in, `NULL` out). The
//! repository's getters stay plain SQL over a connection, and a value that does not open under
//! this host's key is an SQL error, never a silent `NULL`. [`seal_plaintext`] seals rows a
//! migration or an import left in the clear: an export bundle carries them opened (under the
//! bundle's own encryption), and the importer seals them under its own host secret.

mod rekey;
mod seal;

pub use rekey::{CHECK_KEY, RekeyError, rekey};
pub use seal::{SEAL, UNSEAL, install, seal_plaintext};
