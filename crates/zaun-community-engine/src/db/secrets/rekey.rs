//! Moving secrets at rest from the signing-key derivation to `secret.key`, once.
//!
//! `host_meta` row [`CHECK_KEY`] holds `SHA3-256("zaun/v1/secret-key-check" ‖ 0x00 ‖
//! secret)`. Without it the database predates `secret.key` (or is new): every sealed value is
//! opened under the old signing-key key and sealed again under the host secret's, in the
//! caller's transaction, and the row is written. The old key is never used again. With it,
//! a different `secret.key` is refused: its key would open nothing.

use rusqlite::{Connection, OptionalExtension};
use sha3::{Digest, Sha3_256};
use zaun_community_protocol::crypto::SecretKey;

use crate::HostSecret;
use crate::db::secrets::SEAL;
use crate::db::secrets::seal::{AtRestKey, install_unseal};

/// The `host_meta` key of the host secret's check value.
pub const CHECK_KEY: &str = "secrets.key_check";

/// The SQL function that opens values under the old key, while re-sealing.
const LEGACY_UNSEAL: &str = "zaun_unseal_legacy";

/// The host secret cannot be adopted.
#[derive(Debug, thiserror::Error)]
pub enum RekeyError {
    /// `host.db` was sealed under another `secret.key` (a lost or replaced file).
    #[error("secret.key is not the host secret this host.db was sealed under")]
    Mismatch,
    /// SQLite failed, or a value did not open under the old key (nothing changed).
    #[error(transparent)]
    Sqlite(#[from] rusqlite::Error),
}

/// The check value of `secret`.
fn check(secret: &HostSecret) -> [u8; 32] {
    let mut h = Sha3_256::new();
    h.update(b"zaun/v1/secret-key-check\0");
    h.update(secret.expose_secret());
    h.finalize().into()
}

/// Adopts `secret` for the sealed values of `conn` (in a transaction, with
/// [`crate::db::secrets::install`] done for `secret`): re-seals what `host`'s old derivation sealed
/// the first time, refuses another secret afterwards. Returns how many values it re-sealed.
///
/// # Errors
/// [`RekeyError::Mismatch`], or SQLite errors (also a value the old key does not open).
pub fn rekey(
    conn: &Connection,
    host: &SecretKey,
    secret: &HostSecret,
) -> Result<usize, RekeyError> {
    let stored: Option<Vec<u8>> = conn
        .query_row("SELECT v FROM host_meta WHERE k = ?1", [CHECK_KEY], |r| {
            r.get(0)
        })
        .optional()?;
    let expected = check(secret);
    match stored {
        Some(v) if v == expected => return Ok(0),
        Some(_) => return Err(RekeyError::Mismatch),
        None => {}
    }
    let old = AtRestKey::legacy(host)
        .ok_or_else(|| crate::db::secrets::seal::failed("secrets: key derivation failed"))?;
    install_unseal(conn, LEGACY_UNSEAL, old)?;
    let resealed = reseal(conn);
    conn.remove_function(LEGACY_UNSEAL, 5)?;
    let resealed = resealed?;
    conn.execute(
        "INSERT INTO host_meta (k, v) VALUES (?1, ?2)",
        rusqlite::params![CHECK_KEY, expected.as_slice()],
    )?;
    Ok(resealed)
}

fn reseal(conn: &Connection) -> rusqlite::Result<usize> {
    let bots = conn.execute(
        &format!(
            "UPDATE bots SET member_secret_sealed = {SEAL}('member_secret', community_id, \
             bot_id, '', {LEGACY_UNSEAL}('member_secret', community_id, bot_id, '', \
             member_secret_sealed)) WHERE member_secret_sealed IS NOT NULL"
        ),
        [],
    )?;
    let config = conn.execute(
        &format!(
            "UPDATE bot_config SET sealed = {SEAL}('bot_config', community_id, bot_id, key, \
             {LEGACY_UNSEAL}('bot_config', community_id, bot_id, key, sealed)) \
             WHERE sealed IS NOT NULL"
        ),
        [],
    )?;
    let relay = conn.execute(
        &format!(
            "UPDATE attachments SET relay_sender_sealed = {SEAL}('attachment_sender', \
             community_id, attachment_id, '', {LEGACY_UNSEAL}('attachment_sender', \
             community_id, attachment_id, '', relay_sender_sealed)) \
             WHERE relay_sender_sealed IS NOT NULL"
        ),
        [],
    )?;
    let trash = conn.execute(
        &format!(
            "UPDATE attachment_trash SET relay_sender_sealed = {SEAL}('attachment_sender', \
             community_id, attachment_id, '', {LEGACY_UNSEAL}('attachment_sender', \
             community_id, attachment_id, '', relay_sender_sealed)) \
             WHERE relay_sender_sealed IS NOT NULL"
        ),
        [],
    )?;
    Ok(bots + config + relay + trash)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::secrets::{UNSEAL, install};

    /// A database with one value sealed under `host`'s old derivation.
    fn legacy_db(host: &SecretKey) -> Connection {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(
            "CREATE TABLE host_meta (k TEXT PRIMARY KEY, v BLOB NOT NULL);
             CREATE TABLE bots (community_id BLOB, bot_id BLOB, member_secret_sealed BLOB);
             CREATE TABLE bot_config (community_id BLOB, bot_id BLOB, key TEXT, sealed BLOB);
             CREATE TABLE attachments (community_id BLOB, attachment_id BLOB,
                 relay_sender_sealed BLOB);
             CREATE TABLE attachment_trash (community_id BLOB, attachment_id BLOB,
                 relay_sender_sealed BLOB);",
        )
        .unwrap();
        let old = AtRestKey::legacy(host).unwrap();
        let aad = crate::db::secrets::seal::aad([b"bot_config", b"c", b"b", b"token"]);
        let sealed = old.seal(&aad, b"s3cret").unwrap();
        conn.execute(
            "INSERT INTO bot_config VALUES (X'63', X'62', 'token', ?1)",
            [&sealed],
        )
        .unwrap();
        conn
    }

    fn opened(conn: &Connection) -> rusqlite::Result<Vec<u8>> {
        conn.query_row(
            &format!(
                "SELECT {UNSEAL}('bot_config', community_id, bot_id, key, sealed) FROM bot_config"
            ),
            [],
            |r| r.get(0),
        )
    }

    #[test]
    fn values_sealed_under_the_signing_key_are_resealed_once_under_the_host_secret() {
        let host = SecretKey::generate().unwrap();
        let secret = HostSecret::generate().unwrap();
        let conn = legacy_db(&host);
        install(&conn, &secret).unwrap();
        assert!(
            opened(&conn).is_err(),
            "the host secret's key opens nothing yet"
        );
        assert_eq!(rekey(&conn, &host, &secret).unwrap(), 1);
        assert_eq!(opened(&conn).unwrap(), b"s3cret");
        // Done once: the old derivation is not tried again.
        assert_eq!(rekey(&conn, &host, &secret).unwrap(), 0);
        let gone = conn.query_row(
            &format!("SELECT {LEGACY_UNSEAL}('x', 1, 2, 3, NULL)"),
            [],
            |r| r.get::<_, Option<Vec<u8>>>(0),
        );
        assert!(gone.is_err(), "the old key's function is removed");
    }

    #[test]
    fn another_secret_key_is_refused_after_the_first() {
        let host = SecretKey::generate().unwrap();
        let secret = HostSecret::generate().unwrap();
        let conn = legacy_db(&host);
        install(&conn, &secret).unwrap();
        rekey(&conn, &host, &secret).unwrap();
        let other = HostSecret::generate().unwrap();
        assert!(matches!(
            rekey(&conn, &host, &other),
            Err(RekeyError::Mismatch)
        ));
    }
}
