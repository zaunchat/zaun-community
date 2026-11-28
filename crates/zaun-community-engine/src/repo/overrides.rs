//! The `permission_overwrites` table (permissions §2.2).

use rusqlite::{Connection, params};
use zaun_community_protocol::bits::Permissions;
use zaun_community_protocol::ids::{ChannelId, CommunityId};
use zaun_community_protocol::permissions::{Override, OverrideTarget};

use super::sql;

/// Stores `o` on `channel`, replacing an override for the same target.
///
/// # Errors
/// SQLite errors, including `allow & deny != 0` or an empty override (`CHECK`s).
pub fn upsert(
    conn: &Connection,
    community: CommunityId,
    channel: ChannelId,
    o: &Override,
) -> rusqlite::Result<()> {
    let (kind, id) = match o.target {
        OverrideTarget::Role(r) => ("role", *r.as_bytes()),
        OverrideTarget::Member(m) => ("member", *m.as_bytes()),
    };
    conn.execute(
        "INSERT INTO permission_overwrites (community_id, channel_id, target_kind, target_id, \
         allow, deny) VALUES (?1, ?2, ?3, ?4, ?5, ?6) \
         ON CONFLICT (community_id, channel_id, target_kind, target_id) \
         DO UPDATE SET allow = excluded.allow, deny = excluded.deny",
        params![
            community.as_bytes(),
            channel.as_bytes(),
            kind,
            id,
            o.allow.to_i64(),
            o.deny.to_i64()
        ],
    )?;
    Ok(())
}

/// The overrides stored on `channel`, roles first.
///
/// # Errors
/// SQLite errors, or a stored value that does not decode.
pub fn list(
    conn: &Connection,
    community: CommunityId,
    channel: ChannelId,
) -> rusqlite::Result<Vec<Override>> {
    let mut stmt = conn.prepare(
        "SELECT target_kind, target_id, allow, deny FROM permission_overwrites \
         WHERE community_id = ?1 AND channel_id = ?2 ORDER BY target_kind DESC, target_id",
    )?;
    stmt.query_map(params![community.as_bytes(), channel.as_bytes()], |row| {
        let kind: String = row.get(0)?;
        let target = match kind.as_str() {
            "role" => OverrideTarget::Role(sql::id(row, 1)?),
            "member" => OverrideTarget::Member(sql::id(row, 1)?),
            _ => {
                return Err(sql::decode_error(
                    0,
                    rusqlite::types::Type::Text,
                    "unknown override target",
                ));
            }
        };
        Ok(Override {
            target,
            allow: Permissions::from_i64(row.get(2)?),
            deny: Permissions::from_i64(row.get(3)?),
        })
    })?
    .collect()
}
