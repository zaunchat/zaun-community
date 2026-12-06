//! The honoured mentions of a message row (migration 0013, specification §8.5): members and
//! roles as a JSON column, `@everyone` as the [`FLAG_MENTION_EVERYONE`] bit.

use rusqlite::types::Type;
use rusqlite::{Connection, Row, params};
use serde::{Deserialize, Serialize};
use zaun_community_protocol::command::object::Mentions;
use zaun_community_protocol::ids::{CommunityId, MemberId, MessageId, RoleId};

use crate::repo::messages::FLAG_MENTION_EVERYONE;

/// The `mentions` column's shape.
#[derive(Serialize, Deserialize)]
struct Stored {
    members: Vec<MemberId>,
    roles: Vec<RoleId>,
}

/// The `mentions` column: NULL when no member and no role is mentioned.
pub(crate) fn mentions_column(m: &Mentions) -> rusqlite::Result<Option<String>> {
    if m.members.is_empty() && m.roles.is_empty() {
        return Ok(None);
    }
    let stored = Stored {
        members: m.members.clone(),
        roles: m.roles.clone(),
    };
    serde_json::to_string(&stored)
        .map(Some)
        .map_err(|e| rusqlite::Error::ToSqlConversionFailure(Box::new(e)))
}

/// The host's `flags` with the `@everyone` bit set as `m` says.
#[must_use]
pub(crate) fn flags_with(flags: i64, m: &Mentions) -> i64 {
    if m.everyone {
        flags | FLAG_MENTION_EVERYONE
    } else {
        flags & !FLAG_MENTION_EVERYONE
    }
}

/// Reads `mentions` at `idx`, with `@everyone` from the host's `flags`.
pub(crate) fn mentions_of(row: &Row<'_>, idx: usize, flags: i64) -> rusqlite::Result<Mentions> {
    let text: Option<String> = row.get(idx)?;
    let stored = text
        .map(|t| {
            serde_json::from_str::<Stored>(&t).map_err(|e| {
                rusqlite::Error::FromSqlConversionFailure(idx, Type::Text, Box::new(e))
            })
        })
        .transpose()?;
    let (members, roles) = stored.map_or_else(Default::default, |s| (s.members, s.roles));
    Ok(Mentions {
        everyone: flags & FLAG_MENTION_EVERYONE != 0,
        members,
        roles,
    })
}

/// Replaces a live message's mentions (an edit, §8.5).
///
/// # Errors
/// SQLite errors.
pub fn set_mentions(
    conn: &Connection,
    c: CommunityId,
    m: MessageId,
    mentions: &Mentions,
) -> rusqlite::Result<()> {
    let set = if mentions.everyone {
        "flags | ?4"
    } else {
        "flags & ~?4"
    };
    conn.prepare_cached(&format!(
        "UPDATE messages SET mentions = ?3, flags = {set} \
         WHERE community_id = ?1 AND message_id = ?2"
    ))?
    .execute(params![
        c.as_bytes(),
        m.as_bytes(),
        mentions_column(mentions)?,
        FLAG_MENTION_EVERYONE
    ])?;
    Ok(())
}
