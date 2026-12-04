//! The bot parts of a message row (migration 0006, specification §8.14): wire flags,
//! components and the interaction a reply answers, as JSON columns.

use rusqlite::types::Type;
use rusqlite::{Connection, Row, params};
use serde::Serialize;
use serde::de::DeserializeOwned;
use zaun_community_protocol::command::object::{Component, InteractionMetadata};
use zaun_community_protocol::ids::{CommunityId, MessageId};

fn json<T: Serialize>(value: &T) -> rusqlite::Result<String> {
    serde_json::to_string(value).map_err(|e| rusqlite::Error::ToSqlConversionFailure(Box::new(e)))
}

fn parse<T: DeserializeOwned>(row: &Row<'_>, idx: usize) -> rusqlite::Result<Option<T>> {
    let text: Option<String> = row.get(idx)?;
    text.map(|t| {
        serde_json::from_str(&t)
            .map_err(|e| rusqlite::Error::FromSqlConversionFailure(idx, Type::Text, Box::new(e)))
    })
    .transpose()
}

/// The `components` column: NULL when there are none.
pub(crate) fn components_column(c: &[Component]) -> rusqlite::Result<Option<String>> {
    if c.is_empty() {
        Ok(None)
    } else {
        json(&c).map(Some)
    }
}

/// The `interaction_metadata` column.
pub(crate) fn metadata_column(m: Option<&InteractionMetadata>) -> rusqlite::Result<Option<String>> {
    m.map(json).transpose()
}

/// Reads `components` at `idx`.
pub(crate) fn components_of(row: &Row<'_>, idx: usize) -> rusqlite::Result<Vec<Component>> {
    Ok(parse(row, idx)?.unwrap_or_default())
}

/// Reads `interaction_metadata` at `idx`.
pub(crate) fn metadata_of(
    row: &Row<'_>,
    idx: usize,
) -> rusqlite::Result<Option<Box<InteractionMetadata>>> {
    Ok(parse::<InteractionMetadata>(row, idx)?.map(Box::new))
}

/// Reads `wire_flags` at `idx`.
pub(crate) fn flags_of(row: &Row<'_>, idx: usize) -> rusqlite::Result<u32> {
    let v: i64 = row.get(idx)?;
    u32::try_from(v)
        .map_err(|e| rusqlite::Error::FromSqlConversionFailure(idx, Type::Integer, Box::new(e)))
}

/// Replaces a live message's components and/or wire flags.
///
/// # Errors
/// SQLite errors.
pub fn set_parts(
    conn: &Connection,
    c: CommunityId,
    m: MessageId,
    components: Option<&[Component]>,
    wire_flags: Option<u32>,
) -> rusqlite::Result<()> {
    if let Some(list) = components {
        conn.prepare_cached(
            "UPDATE messages SET components = ?3 WHERE community_id = ?1 AND message_id = ?2",
        )?
        .execute(params![
            c.as_bytes(),
            m.as_bytes(),
            components_column(list)?
        ])?;
    }
    if let Some(bits) = wire_flags {
        conn.prepare_cached(
            "UPDATE messages SET wire_flags = ?3 WHERE community_id = ?1 AND message_id = ?2",
        )?
        .execute(params![c.as_bytes(), m.as_bytes(), i64::from(bits)])?;
    }
    Ok(())
}
