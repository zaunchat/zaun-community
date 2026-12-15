//! Deleting a community for good (`schema.md`, "Deleting a community"; `zaun-host purge`) and
//! compacting `host.db` (`zaun-host compact`). Both run while the host is stopped.
//!
//! A purge deletes every row of the community: each exported table, children first, then the
//! host-local tables that name it (connections, idempotency records, public distribution,
//! attachment trash and sends, voice stays, interactions, its rate counters), `outbox` rows
//! with their events, and the `communities` row last, in one transaction. `secure_delete`
//! overwrites the freed cells; the `VACUUM` and WAL truncation after it leave no copy in free
//! pages or in `host.db-wal`. Files outside `host.db` (attachments, bot storage) are the
//! caller's: [`PurgeSummary::bots`] names the bots whose data to remove, and
//! [`PurgeSummary::attachments`] the attachments whose uploads the transport still holds (a
//! relay-only file's adopted sender description) and must forget.

use rusqlite::{Connection, OptionalExtension};
use zaun_community_protocol::ids::{AttachmentId, BotId, CommunityId};

use crate::Engine;
use crate::db::DbError;
use crate::export::TABLES;

/// Host-local tables with a `community_id` column (the exported ones are in [`TABLES`]).
const LOCAL_TABLES: &[&str] = &[
    "connections",
    "idempotency",
    "public_events",
    "public_distribution",
    "attachment_trash",
    "attachment_sends",
    // Deleting expressions fills `expression_trash` (a trigger); the purge removes the files.
    "expression_trash",
    "expression_uploads",
    "avatar_uploads",
    "banner_uploads",
    "community_icon_uploads",
    "community_banner_uploads",
    "voice_participants",
    "interactions",
    "automod_revisions",
    "bot_logs",
];

/// `rate_counters` scopes keyed by a community id.
const COMMUNITY_SCOPES: &str = "('admission_community', 'report_community')";

/// What a purge removed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PurgeSummary {
    /// The community.
    pub community_id: CommunityId,
    /// Rows deleted, over every table.
    pub rows: u64,
    /// Its bots, whose storage the caller removes (`bots/<bot_id>/`).
    pub bots: Vec<BotId>,
    /// Its attachments, and those in the trash: the caller has the transport forget their
    /// uploads (the sender descriptions of relay-only files it took over, and its own).
    pub attachments: Vec<AttachmentId>,
    /// Whether the compaction after it completed (another reader can keep the WAL from
    /// emptying; [`Engine::compact`] then finishes the job).
    pub compacted: bool,
}

/// A purge or a compaction failed; a failed purge deleted nothing.
#[derive(Debug, thiserror::Error)]
pub enum PurgeError {
    /// This host has no such community.
    #[error("this host has no such community")]
    NotFound,
    /// The database.
    #[error(transparent)]
    Db(#[from] DbError),
}

impl From<rusqlite::Error> for PurgeError {
    fn from(e: rusqlite::Error) -> Self {
        Self::Db(e.into())
    }
}

impl Engine {
    /// Deletes community `c` and everything of it in `host.db`, then compacts the file. Run
    /// it only while no client is served.
    ///
    /// # Errors
    /// [`PurgeError::NotFound`], or a database error (nothing is deleted then).
    pub fn purge_community(&mut self, c: CommunityId) -> Result<PurgeSummary, PurgeError> {
        let mut summary = self.db.transaction(|tx| purge(tx, c))?;
        // Nothing of a held post or edit is in the database; it goes with its community.
        self.host.reviews.borrow_mut().forget_community(c);
        // Its compiled AutoMod rules too: a later import of the same community starts over.
        self.host.automod.borrow_mut().forget(c);
        summary.compacted = match self.db.compact() {
            Ok(()) => true,
            Err(DbError::CheckpointBusy) => false,
            Err(e) => return Err(e.into()),
        };
        Ok(summary)
    }

    /// `VACUUM`, then the WAL checkpointed and truncated: freed pages and old page images
    /// leave the files. Run it only while no client is served.
    ///
    /// # Errors
    /// A database error, or [`DbError::CheckpointBusy`] when a reader kept the WAL.
    pub fn compact(&mut self) -> Result<(), DbError> {
        self.db.compact()
    }
}

fn purge(tx: &Connection, c: CommunityId) -> Result<PurgeSummary, PurgeError> {
    let id = c.as_bytes();
    let exists: Option<i64> = tx
        .query_row(
            "SELECT 1 FROM communities WHERE community_id = ?1",
            [id],
            |r| r.get(0),
        )
        .optional()?;
    if exists.is_none() {
        return Err(PurgeError::NotFound);
    }
    let mut stmt = tx.prepare("SELECT bot_id FROM bots WHERE community_id = ?1")?;
    let bots = stmt
        .query_map([id], |r| r.get::<_, Vec<u8>>(0))?
        .filter_map(|b| match b {
            Ok(b) => <[u8; 16]>::try_from(b)
                .ok()
                .map(|b| Ok(BotId::from_bytes(b))),
            Err(e) => Some(Err(e)),
        })
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let attachments = ids(
        tx,
        "SELECT attachment_id FROM attachments WHERE community_id = ?1 \
         UNION SELECT attachment_id FROM attachment_trash WHERE community_id = ?1",
        id,
    )?
    .into_iter()
    .map(AttachmentId::from_bytes)
    .collect();
    // Rows refer to each other within the community (members to members, the owner row);
    // every foreign key is checked once, at commit.
    tx.execute_batch("PRAGMA defer_foreign_keys = ON")?;
    let mut rows = 0u64;
    let children = TABLES
        .iter()
        .rev()
        .map(|(t, _)| *t)
        .filter(|t| *t != "communities");
    // Deleting attachments fills `attachment_trash` (a trigger), so the local tables go after.
    for table in children.chain(LOCAL_TABLES.iter().copied()) {
        rows += tx.execute(
            &format!("DELETE FROM {table} WHERE community_id = ?1"),
            [id],
        )? as u64;
    }
    rows += tx.execute(
        &format!("DELETE FROM rate_counters WHERE scope IN {COMMUNITY_SCOPES} AND scope_key = ?1"),
        [id],
    )? as u64;
    rows += tx.execute("DELETE FROM communities WHERE community_id = ?1", [id])? as u64;
    Ok(PurgeSummary {
        community_id: c,
        rows,
        bots,
        attachments,
        compacted: false,
    })
}

/// The 16-byte ids `sql` selects for community `id`; a malformed one is skipped.
fn ids(tx: &Connection, sql: &str, id: &[u8]) -> rusqlite::Result<Vec<[u8; 16]>> {
    let mut stmt = tx.prepare(sql)?;
    let rows = stmt
        .query_map([id], |r| r.get::<_, Vec<u8>>(0))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(rows
        .into_iter()
        .filter_map(|b| <[u8; 16]>::try_from(b).ok())
        .collect())
}
