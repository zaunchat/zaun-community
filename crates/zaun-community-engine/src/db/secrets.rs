//! Secrets at rest in `host.db` (migration 0018): a hosted bot's member secret and the values
//! of its settings are sealed with XChaCha20-Poly1305 under a key derived from the host secret
//! (`secret.key`, [`HostSecret`]), so a copy of `host.db` alone (a backup, a stolen disk
//! image) does not give them away.
//!
//! The key is `HKDF-SHA3-256(salt = "zaun/v1/at-rest", ikm = host secret,
//! info = "xchacha20poly1305")`. Hosts before `secret.key` derived it from the signing key;
//! [`rekey`] re-seals their values once ([`Writer::seal_secrets`](crate::db::Writer::seal_secrets)).
//! A sealed value is `0x01 ‖ nonce[24] ‖ ciphertext ‖ tag[16]`
//! with a fresh random nonce; its associated data binds it to its column, community, bot and
//! setting key, so a value cannot be moved to another row or column.
//!
//! The key rides on the connection as two SQL functions, registered by [`install`]:
//! `zaun_seal(column, community_id, bot_id, key, plaintext)` and
//! `zaun_unseal(column, community_id, bot_id, key, sealed)` (`NULL` in, `NULL` out). The
//! repository's getters stay plain SQL over a connection, and a value that does not open under
//! this host's key is an SQL error, never a silent `NULL`. [`seal_plaintext`] seals rows a
//! migration or an import left in the clear: an export bundle carries them opened (under the
//! bundle's own encryption), and the importer seals them under its own host secret.

mod rekey;

pub use rekey::{CHECK_KEY, RekeyError, rekey};

use chacha20poly1305::aead::{Aead, KeyInit, Payload};
use chacha20poly1305::{XChaCha20Poly1305, XNonce};
use hkdf::SimpleHkdf;
use rusqlite::Connection;
use rusqlite::functions::{Context, FunctionFlags};
use rusqlite::types::{Value, ValueRef};
use sha3::Sha3_256;
use zaun_community_protocol::crypto::SecretKey;
use zeroize::Zeroizing;

use crate::HostSecret;

/// The SQL function that seals.
pub const SEAL: &str = "zaun_seal";
/// The SQL function that opens.
pub const UNSEAL: &str = "zaun_unseal";

const VERSION: u8 = 0x01;
const NONCE_LEN: usize = 24;
const SALT: &[u8] = b"zaun/v1/at-rest";
/// The salt of the signing-key derivation hosts used before `secret.key` (only [`rekey`]).
const LEGACY_SALT: &[u8] = b"zaun/v1/host-db-secrets";
const INFO: &[u8] = b"xchacha20poly1305";
const AAD_LABEL: &[u8] = b"zaun/v1/host-db-secret";

/// The secrets-at-rest key of one host.
struct AtRestKey(Zeroizing<[u8; 32]>);

impl AtRestKey {
    fn derive(secret: &HostSecret) -> Option<Self> {
        Self::hkdf(SALT, secret.expose_secret())
    }

    /// The key hosts derived from the signing key before `secret.key` (re-sealing only).
    fn legacy(host: &SecretKey) -> Option<Self> {
        Self::hkdf(LEGACY_SALT, host.expose_secret())
    }

    fn hkdf(salt: &[u8], ikm: &[u8]) -> Option<Self> {
        let mut okm = Zeroizing::new([0u8; 32]);
        SimpleHkdf::<Sha3_256>::new(Some(salt), ikm)
            .expand(INFO, okm.as_mut_slice())
            .ok()?;
        Some(Self(okm))
    }

    fn cipher(&self) -> Option<XChaCha20Poly1305> {
        XChaCha20Poly1305::new_from_slice(self.0.as_slice()).ok()
    }

    fn seal(&self, aad: &[u8], plain: &[u8]) -> Option<Vec<u8>> {
        let mut nonce = [0u8; NONCE_LEN];
        getrandom::fill(&mut nonce).ok()?;
        let ct = self
            .cipher()?
            .encrypt(&XNonce::from(nonce), Payload { msg: plain, aad })
            .ok()?;
        let mut out = Vec::with_capacity(1 + NONCE_LEN + ct.len());
        out.push(VERSION);
        out.extend_from_slice(&nonce);
        out.extend_from_slice(&ct);
        Some(out)
    }

    fn open(&self, aad: &[u8], sealed: &[u8]) -> Option<Zeroizing<Vec<u8>>> {
        let (&version, rest) = sealed.split_first()?;
        if version != VERSION || rest.len() < NONCE_LEN {
            return None;
        }
        let (nonce, ct) = rest.split_at(NONCE_LEN);
        let nonce: [u8; NONCE_LEN] = nonce.try_into().ok()?;
        self.cipher()?
            .decrypt(&XNonce::from(nonce), Payload { msg: ct, aad })
            .ok()
            .map(Zeroizing::new)
    }
}

/// The associated data: label, then each field length-prefixed.
fn aad(fields: [&[u8]; 4]) -> Vec<u8> {
    let mut out = AAD_LABEL.to_vec();
    for f in fields {
        out.extend_from_slice(&u32::try_from(f.len()).unwrap_or(u32::MAX).to_be_bytes());
        out.extend_from_slice(f);
    }
    out
}

fn bytes_arg<'a>(ctx: &'a Context<'_>, i: usize) -> rusqlite::Result<Option<&'a [u8]>> {
    match ctx.get_raw(i) {
        ValueRef::Null => Ok(None),
        ValueRef::Blob(b) | ValueRef::Text(b) => Ok(Some(b)),
        _ => Err(rusqlite::Error::UserFunctionError(
            "secrets: an argument is not text or a blob".into(),
        )),
    }
}

/// The associated data from the first four arguments, and the fifth.
fn args<'a>(ctx: &'a Context<'_>) -> rusqlite::Result<(Vec<u8>, Option<&'a [u8]>)> {
    let field = |i| bytes_arg(ctx, i).map(Option::unwrap_or_default);
    let aad = aad([field(0)?, field(1)?, field(2)?, field(3)?]);
    Ok((aad, bytes_arg(ctx, 4)?))
}

fn failed(what: &str) -> rusqlite::Error {
    rusqlite::Error::UserFunctionError(what.into())
}

/// Registers [`SEAL`] and [`UNSEAL`] on `conn` with the key derived from `secret`.
///
/// # Errors
/// SQLite errors, or a key that cannot be derived.
pub fn install(conn: &Connection, secret: &HostSecret) -> rusqlite::Result<()> {
    let key = AtRestKey::derive(secret).ok_or_else(|| failed("secrets: key derivation failed"))?;
    let flags = FunctionFlags::SQLITE_UTF8 | FunctionFlags::SQLITE_DIRECTONLY;
    let key = std::sync::Arc::new(key);
    let sealer = std::sync::Arc::clone(&key);
    conn.create_scalar_function(SEAL, 5, flags, move |ctx| {
        let (aad, plain) = args(ctx)?;
        let Some(plain) = plain else {
            return Ok(Value::Null);
        };
        sealer
            .seal(&aad, plain)
            .map(Value::Blob)
            .ok_or_else(|| failed("secrets: sealing failed"))
    })?;
    conn.create_scalar_function(UNSEAL, 5, flags, move |ctx| {
        let (aad, sealed) = args(ctx)?;
        let Some(sealed) = sealed else {
            return Ok(Value::Null);
        };
        // The copy SQLite takes is outside our control; ours is zeroized.
        key.open(&aad, sealed)
            .map(|plain| Value::Blob(plain.to_vec()))
            .ok_or_else(|| failed("secrets: a sealed value does not open under this host key"))
    })
}

/// Registers `name` on `conn` as an unseal function under `key` (the re-sealing's old key).
fn install_unseal(conn: &Connection, name: &str, key: AtRestKey) -> rusqlite::Result<()> {
    let flags = FunctionFlags::SQLITE_UTF8 | FunctionFlags::SQLITE_DIRECTONLY;
    conn.create_scalar_function(name, 5, flags, move |ctx| {
        let (aad, sealed) = args(ctx)?;
        let Some(sealed) = sealed else {
            return Ok(Value::Null);
        };
        key.open(&aad, sealed)
            .map(|plain| Value::Blob(plain.to_vec()))
            .ok_or_else(|| failed("secrets: a sealed value does not open under the old key"))
    })
}

/// Seals every plaintext member secret and setting value (after migration 0018, or an
/// import), and returns how many rows it sealed. Needs [`install`] on `conn`.
///
/// # Errors
/// SQLite errors.
pub fn seal_plaintext(conn: &Connection) -> rusqlite::Result<usize> {
    let bots = conn.execute(
        &format!(
            "UPDATE bots SET member_secret_sealed = \
             {SEAL}('member_secret', community_id, bot_id, '', member_secret), \
             member_secret = NULL WHERE member_secret IS NOT NULL"
        ),
        [],
    )?;
    let config = conn.execute(
        &format!(
            "UPDATE bot_config SET sealed = {SEAL}('bot_config', community_id, bot_id, key, \
             CAST(value AS BLOB)), value = NULL WHERE value IS NOT NULL"
        ),
        [],
    )?;
    Ok(bots + config)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key() -> HostSecret {
        HostSecret::generate().unwrap()
    }

    #[test]
    fn a_sealed_value_opens_only_with_its_key_and_its_row() {
        let (a, b) = (
            AtRestKey::derive(&key()).unwrap(),
            AtRestKey::derive(&key()).unwrap(),
        );
        let here = aad([b"bot_config", b"c", b"b", b"token"]);
        let sealed = a.seal(&here, b"s3cret").unwrap();
        assert_eq!(sealed.len(), 1 + 24 + 6 + 16);
        assert_eq!(a.open(&here, &sealed).unwrap().as_slice(), b"s3cret");
        assert!(b.open(&here, &sealed).is_none(), "another host's key");
        let moved = aad([b"bot_config", b"c", b"b", b"other"]);
        assert!(a.open(&moved, &sealed).is_none(), "another setting");
        // Field boundaries are part of the data: ("ab","c") is not ("a","bc").
        let shifted = aad([b"bot_confi", b"gc", b"b", b"token"]);
        assert!(a.open(&shifted, &sealed).is_none());
        assert_ne!(a.seal(&here, b"s3cret").unwrap(), sealed, "fresh nonce");
    }

    #[test]
    fn the_sql_functions_round_trip_and_refuse_a_foreign_value() {
        let conn = Connection::open_in_memory().unwrap();
        install(&conn, &key()).unwrap();
        let sealed: Vec<u8> = conn
            .query_row(
                "SELECT zaun_seal('x', X'01', X'02', 'k', 'hello')",
                [],
                |r| r.get(0),
            )
            .unwrap();
        let opened: Vec<u8> = conn
            .query_row(
                "SELECT zaun_unseal('x', X'01', X'02', 'k', ?1)",
                [&sealed],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(opened, b"hello");
        let null: Option<Vec<u8>> = conn
            .query_row(
                "SELECT zaun_unseal('x', X'01', X'02', 'k', NULL)",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert!(null.is_none());
        let other = Connection::open_in_memory().unwrap();
        install(&other, &key()).unwrap();
        let refused = other.query_row(
            "SELECT zaun_unseal('x', X'01', X'02', 'k', ?1)",
            [&sealed],
            |r| r.get::<_, Vec<u8>>(0),
        );
        assert!(refused.is_err(), "fails closed under another key");
    }
}
