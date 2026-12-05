//! A hosted bot's member secret (migration 0007, ADR-0020): kept so the host can sign the
//! bot's voice key packages and sender keys (ADR-0018) as that member, and nothing else.
//! Sealed under the host key at rest (migration 0015, [`crate::db::secrets`]).

use rusqlite::{Connection, OptionalExtension, params};
use zaun_community_protocol::crypto::SecretKey;
use zaun_community_protocol::ids::{BotId, CommunityId};
use zeroize::Zeroize;

/// Stores `key` as bot `bot`'s member secret.
///
/// # Errors
/// SQLite errors.
pub fn set_secret(
    conn: &Connection,
    community: CommunityId,
    bot: BotId,
    key: &SecretKey,
) -> rusqlite::Result<()> {
    conn.prepare_cached(
        "UPDATE bots SET member_secret_sealed = \
         zaun_seal('member_secret', community_id, bot_id, '', ?3), member_secret = NULL \
         WHERE community_id = ?1 AND bot_id = ?2",
    )?
    .execute(params![
        community.as_bytes(),
        bot.as_bytes(),
        key.expose_secret().as_slice()
    ])?;
    Ok(())
}

/// Bot `bot`'s member secret, if the host kept one.
///
/// # Errors
/// SQLite errors, including a sealed secret that does not open under this host's key.
pub fn secret(
    conn: &Connection,
    community: CommunityId,
    bot: BotId,
) -> rusqlite::Result<Option<SecretKey>> {
    let bytes: Option<Option<Vec<u8>>> = conn
        .prepare_cached(
            "SELECT coalesce(member_secret, zaun_unseal('member_secret', community_id, bot_id, \
             '', member_secret_sealed)) FROM bots WHERE community_id = ?1 AND bot_id = ?2",
        )?
        .query_row(params![community.as_bytes(), bot.as_bytes()], |r| r.get(0))
        .optional()?;
    let Some(Some(mut bytes)) = bytes else {
        return Ok(None);
    };
    let key = <&[u8; 64]>::try_from(bytes.as_slice())
        .ok()
        .map(SecretKey::from_bytes);
    bytes.zeroize();
    Ok(key)
}
