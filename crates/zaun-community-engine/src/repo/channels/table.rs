//! The `channels` rows and their history policies: the record, insert, reads.

use rusqlite::{Connection, OptionalExtension, Row, params};
use zaun_community_protocol::ids::{ChannelId, CommunityId};
use zaun_community_protocol::limits::VOICE_BITRATE_DEFAULT;
use zaun_community_protocol::model::{ChannelKind, HistoryAccess, TypingMode};

use crate::repo::channels::text::{history_text, kind_text, parse_history, parse_kind};
use crate::repo::sql;

/// A `channels` row, without its community.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChannelRecord {
    /// The channel.
    pub channel_id: ChannelId,
    /// Its kind.
    pub kind: ChannelKind,
    /// Display name.
    pub name: String,
    /// Topic.
    pub topic: Option<String>,
    /// Parent category.
    pub parent_id: Option<ChannelId>,
    /// Position among siblings.
    pub position: u32,
    /// Follows the parent's overrides (permissions §2.4).
    pub sync_with_parent: bool,
    /// Slowmode in seconds.
    pub slowmode_s: u32,
    /// The `locked` flag (permissions §3.3, 7d).
    pub locked: bool,
    /// Who sees typing (§10.5).
    pub typing: TypingMode,
    /// Retention in seconds; `None` keeps messages.
    pub retention_s: Option<u64>,
    /// The most messages kept (`retention.max_count`); `None` keeps every message.
    pub retention_count: Option<u64>,
    /// The current history policy.
    pub history: HistoryAccess,
    /// The current `channel_history_policies.rev`.
    pub history_rev: u64,
    /// Creation time.
    pub created_at: u64,
    /// Voice channels: the most participants (`config.user_limit`).
    pub user_limit: Option<u32>,
    /// End-to-end encrypted (ADR-0023, `config.encrypted`); fixed at creation.
    pub encrypted: bool,
    /// Voice channels: the Opus bitrate set for it (`config.bitrate`), bits per second;
    /// `None` takes [`VOICE_BITRATE_DEFAULT`].
    pub bitrate: Option<u32>,
}

impl ChannelRecord {
    /// A voice channel's bitrate, the default when none was set; `None` for other kinds.
    #[must_use]
    pub fn voice_bitrate(&self) -> Option<u32> {
        (self.kind == ChannelKind::Voice).then(|| self.bitrate.unwrap_or(VOICE_BITRATE_DEFAULT))
    }
}

const COLUMNS: &str = "channel_id, kind, name, topic, parent_id, position, sync_with_parent, \
    slowmode_s, locked, retention_s, history_access, history_last_n, history_policy_rev, created_at, \
    typing, retention_count";
/// [`COLUMNS`] plus the kind-specific settings kept in `config`.
const SELECT: &str = "channel_id, kind, name, topic, parent_id, position, sync_with_parent, \
    slowmode_s, locked, retention_s, history_access, history_last_n, history_policy_rev, \
    created_at, json_extract(config, '$.user_limit'), typing, retention_count, \
    coalesce(json_extract(config, '$.encrypted'), 0), json_extract(config, '$.bitrate')";

/// The `config` JSON of `rec`: its kind-specific settings, the unset ones absent.
#[must_use]
pub fn config_json(rec: &ChannelRecord) -> String {
    let mut config = serde_json::Map::new();
    if let Some(n) = rec.user_limit {
        config.insert("user_limit".to_owned(), n.into());
    }
    if rec.encrypted {
        config.insert("encrypted".to_owned(), true.into());
    }
    if let Some(bps) = rec.bitrate {
        config.insert("bitrate".to_owned(), bps.into());
    }
    serde_json::Value::Object(config).to_string()
}

/// The `json_patch` that sets `rec`'s kind-specific settings in `config`: an unset one is
/// `null`, which removes it. `encrypted` is fixed at creation and never patched.
#[must_use]
pub(crate) fn config_patch(rec: &ChannelRecord) -> String {
    serde_json::json!({ "user_limit": rec.user_limit, "bitrate": rec.bitrate }).to_string()
}

/// Inserts `rec` and its history policy revision.
///
/// # Errors
/// SQLite errors (foreign keys, `CHECK`s).
pub fn insert(
    conn: &Connection,
    community: CommunityId,
    rec: &ChannelRecord,
) -> rusqlite::Result<()> {
    let (access, last_n) = history_text(rec.history);
    conn.prepare_cached(&format!(
        "INSERT INTO channels (community_id, {COLUMNS}, config) VALUES \
             (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?18)"
    ))?
    .execute(params![
        community.as_bytes(),
        rec.channel_id.as_bytes(),
        kind_text(rec.kind),
        rec.name,
        rec.topic,
        rec.parent_id.as_ref().map(ChannelId::as_bytes),
        rec.position,
        rec.sync_with_parent,
        rec.slowmode_s,
        rec.locked,
        sql::opt_int(rec.retention_s)?,
        access,
        last_n,
        sql::int(rec.history_rev)?,
        sql::int(rec.created_at)?,
        typing_text(rec.typing),
        sql::opt_int(rec.retention_count)?,
        config_json(rec),
    ])?;
    conn.prepare_cached(
        "INSERT INTO channel_history_policies (community_id, channel_id, rev, access, last_n, \
         created_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
    )?
    .execute(params![
        community.as_bytes(),
        rec.channel_id.as_bytes(),
        sql::int(rec.history_rev)?,
        access,
        last_n,
        sql::int(rec.created_at)?,
    ])?;
    Ok(())
}

/// Channel `channel` of `community`.
///
/// # Errors
/// SQLite errors, or a stored value that does not decode.
pub fn get(
    conn: &Connection,
    community: CommunityId,
    channel: ChannelId,
) -> rusqlite::Result<Option<ChannelRecord>> {
    conn.prepare_cached(&format!(
        "SELECT {SELECT} FROM channels WHERE community_id = ?1 AND channel_id = ?2"
    ))?
    .query_row(params![community.as_bytes(), channel.as_bytes()], decode)
    .optional()
}

/// Every channel of `community` except DMs, ordered by id (the snapshot page order).
///
/// # Errors
/// SQLite errors, or a stored value that does not decode.
pub fn list(conn: &Connection, community: CommunityId) -> rusqlite::Result<Vec<ChannelRecord>> {
    let mut stmt = conn.prepare_cached(&format!(
        "SELECT {SELECT} FROM channels WHERE community_id = ?1 AND channel_id NOT IN \
         (SELECT channel_id FROM dm_channels WHERE community_id = ?1) ORDER BY channel_id"
    ))?;
    stmt.query_map([community.as_bytes()], decode)?.collect()
}

/// The history policy of revision `rev` of a channel.
///
/// # Errors
/// SQLite errors, or a stored value that does not decode.
pub fn policy(
    conn: &Connection,
    community: CommunityId,
    channel: ChannelId,
    rev: u64,
) -> rusqlite::Result<Option<HistoryAccess>> {
    conn.prepare_cached(
        "SELECT access, last_n FROM channel_history_policies \
         WHERE community_id = ?1 AND channel_id = ?2 AND rev = ?3",
    )?
    .query_row(
        params![community.as_bytes(), channel.as_bytes(), sql::int(rev)?],
        |row| {
            let access: String = row.get(0)?;
            parse_history(&access, row.get(1)?)
                .ok_or_else(|| sql::decode_error(0, rusqlite::types::Type::Text, "history"))
        },
    )
    .optional()
}

/// The lowest and highest `created_seq` of the messages accepted under revision `rev` of the
/// channel (deleted ones included); `None` when there are none. Two seeks on
/// `messages_by_rev`.
///
/// # Errors
/// SQLite errors.
pub fn rev_span(
    conn: &Connection,
    community: CommunityId,
    channel: ChannelId,
    rev: u64,
) -> rusqlite::Result<Option<(u64, u64)>> {
    let mut span = [None, None];
    for (i, f) in ["min", "max"].into_iter().enumerate() {
        span[i] = conn
            .prepare_cached(&format!(
                "SELECT {f}(created_seq) FROM messages WHERE community_id = ?1 \
                 AND channel_id = ?2 AND policy_rev = ?3"
            ))?
            .query_row(
                params![community.as_bytes(), channel.as_bytes(), sql::int(rev)?],
                |row| row.get::<_, Option<i64>>(0),
            )?
            .and_then(|v| u64::try_from(v).ok());
    }
    Ok(span[0].zip(span[1]))
}

/// The highest `created_seq` at or below `upto` of a message accepted under a
/// `since_joined` or `none` revision of the channel; 0 when none. One seek per such revision
/// (`messages_by_rev`); a channel that never had one costs one primary-key range read.
///
/// # Errors
/// SQLite errors.
pub fn last_restricted_message(
    conn: &Connection,
    community: CommunityId,
    channel: ChannelId,
    upto: u64,
) -> rusqlite::Result<u64> {
    let strict = conn
        .prepare_cached(
            "SELECT rev FROM channel_history_policies WHERE community_id = ?1 \
             AND channel_id = ?2 AND access IN ('since_joined', 'none')",
        )?
        .query_map(params![community.as_bytes(), channel.as_bytes()], |row| {
            sql::uint(row, 0)
        })?
        .collect::<rusqlite::Result<Vec<u64>>>()?;
    let mut last = conn.prepare_cached(
        "SELECT max(created_seq) FROM messages WHERE community_id = ?1 AND channel_id = ?2 \
         AND policy_rev = ?3 AND created_seq <= ?4",
    )?;
    let mut out = 0;
    for rev in strict {
        let seq: Option<i64> = last.query_row(
            params![
                community.as_bytes(),
                channel.as_bytes(),
                sql::int(rev)?,
                sql::int(upto)?
            ],
            |row| row.get(0),
        )?;
        out = out.max(seq.map_or(0, |s| u64::try_from(s).unwrap_or(0)));
    }
    Ok(out)
}

fn decode(row: &Row<'_>) -> rusqlite::Result<ChannelRecord> {
    let access: String = row.get(10)?;
    Ok(ChannelRecord {
        channel_id: sql::id(row, 0)?,
        kind: sql::text(row, 1, parse_kind)?,
        name: row.get(2)?,
        topic: row.get(3)?,
        parent_id: sql::opt_id(row, 4)?,
        position: row.get(5)?,
        sync_with_parent: row.get(6)?,
        slowmode_s: row.get(7)?,
        locked: row.get(8)?,
        retention_s: sql::opt_uint(row, 9)?,
        history: parse_history(&access, row.get(11)?)
            .ok_or_else(|| sql::decode_error(10, rusqlite::types::Type::Text, "history"))?,
        history_rev: sql::uint(row, 12)?,
        created_at: sql::uint(row, 13)?,
        user_limit: row.get(14)?,
        typing: sql::text(row, 15, parse_typing)?,
        retention_count: sql::opt_uint(row, 16)?,
        encrypted: row.get(17)?,
        bitrate: row.get(18)?,
    })
}

/// The stored text of a typing mode.
#[must_use]
pub const fn typing_text(mode: TypingMode) -> &'static str {
    match mode {
        TypingMode::Named => "named",
        TypingMode::Anonymous => "anonymous",
        TypingMode::Off => "off",
    }
}

fn parse_typing(text: &str) -> Option<TypingMode> {
    [TypingMode::Named, TypingMode::Anonymous, TypingMode::Off]
        .into_iter()
        .find(|m| typing_text(*m) == text)
}
