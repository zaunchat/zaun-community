//! What an import would bring in (`zaun-host import --dry-run`): the bundle loaded in a
//! transaction that is rolled back, then the people who could run the community and the bots
//! with what they were granted, read from those rows before the rollback.

use std::io;

use rusqlite::{Connection, Row, params};
use zaun_community_protocol::bits::Permissions;
use zaun_community_protocol::ids::{BotId, MemberId};

use crate::export::{FileSink, ImportSummary};
use crate::transport::FileRef;

/// A 16-byte id column.
fn id(row: &Row<'_>, i: usize) -> rusqlite::Result<[u8; 16]> {
    row.get::<_, Vec<u8>>(i)?.try_into().map_err(|_| {
        rusqlite::Error::FromSqlConversionFailure(
            i,
            rusqlite::types::Type::Blob,
            "an id that is not 16 bytes".into(),
        )
    })
}

/// Permission bits as SQLite stores them (an i64 with the same bits).
fn bits(stored: i64) -> Permissions {
    Permissions::from_bits_retain(u64::from_be_bytes(stored.to_be_bytes()))
}

/// A member who could run the community after the import.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PreviewAdmin {
    /// The member.
    pub member_id: MemberId,
    /// Its nickname, if it has one.
    pub nickname: Option<String>,
    /// The community's owner (otherwise: holds a role with `ADMINISTRATOR`).
    pub owner: bool,
}

/// A bot the import would install, with its grants.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PreviewBot {
    /// The bot.
    pub bot_id: BotId,
    /// Its app id.
    pub app_id: String,
    /// Its name.
    pub name: String,
    /// Its version.
    pub version: String,
    /// `enabled`, `disabled`, `pending_approval` or `crashed`.
    pub state: String,
    /// Whether its package is signed.
    pub signed: bool,
    /// The permission bits of its managed role.
    pub permissions: Permissions,
    /// Its granted capabilities, as stored (`Grants` JSON).
    pub grants: String,
}

/// What [`Engine::preview_import`](crate::Engine::preview_import) found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImportPreview {
    /// What the import would load.
    pub summary: ImportSummary,
    /// The owner and every member with `ADMINISTRATOR`, by member id.
    pub admins: Vec<PreviewAdmin>,
    /// Whether `@everyone` holds `ADMINISTRATOR` (every member could run the community).
    pub everyone_admin: bool,
    /// The bots, by app id.
    pub bots: Vec<PreviewBot>,
}

/// A [`FileSink`] that keeps nothing: a dry run writes no attachment file.
#[derive(Debug, Default)]
pub(super) struct Discard;

impl FileSink for Discard {
    fn create(&mut self, _: FileRef) -> io::Result<()> {
        Ok(())
    }
    fn write(&mut self, _: &[u8]) -> io::Result<()> {
        Ok(())
    }
    fn commit(&mut self) -> io::Result<()> {
        Ok(())
    }
    fn discard(&mut self) {}
}

/// Reads the preview of the community just loaded in `tx`.
pub(super) fn read(tx: &Connection, summary: ImportSummary) -> rusqlite::Result<ImportPreview> {
    let c = summary.community_id;
    let admin = i64::from_be_bytes(Permissions::ADMINISTRATOR.bits().to_be_bytes());
    let mut stmt = tx.prepare(
        "SELECT m.member_id, m.nickname, coalesce(c.owner_member_id = m.member_id, 0) \
         FROM members m JOIN communities c ON c.community_id = m.community_id \
         WHERE m.community_id = ?1 AND m.state IN ('active', 'probation', 'suspended') \
         AND (c.owner_member_id = m.member_id OR EXISTS (SELECT 1 FROM member_roles mr \
         JOIN roles r ON r.community_id = mr.community_id AND r.role_id = mr.role_id \
         WHERE mr.community_id = m.community_id AND mr.member_id = m.member_id \
         AND (r.permissions & ?2) != 0)) ORDER BY m.member_id",
    )?;
    let admins = stmt
        .query_map(params![c.as_bytes(), admin], |r| {
            Ok(PreviewAdmin {
                member_id: MemberId::from_bytes(id(r, 0)?),
                nickname: r.get(1)?,
                owner: r.get(2)?,
            })
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let everyone_admin: bool = tx.query_row(
        "SELECT count(*) > 0 FROM roles WHERE community_id = ?1 AND role_id = zeroblob(16) \
         AND (permissions & ?2) != 0",
        params![c.as_bytes(), admin],
        |r| r.get(0),
    )?;
    let mut stmt = tx.prepare(
        "SELECT b.bot_id, b.app_id, b.name, b.version, b.state, b.signed, \
         coalesce(r.permissions, 0), b.grants FROM bots b LEFT JOIN roles r \
         ON r.community_id = b.community_id AND r.role_id = b.role_id \
         WHERE b.community_id = ?1 ORDER BY b.app_id",
    )?;
    let bots = stmt
        .query_map([c.as_bytes()], |r| {
            Ok(PreviewBot {
                bot_id: BotId::from_bytes(id(r, 0)?),
                app_id: r.get(1)?,
                name: r.get(2)?,
                version: r.get(3)?,
                state: r.get(4)?,
                signed: r.get(5)?,
                permissions: bits(r.get(6)?),
                grants: r.get(7)?,
            })
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(ImportPreview {
        summary,
        admins,
        everyone_admin,
        bots,
    })
}
