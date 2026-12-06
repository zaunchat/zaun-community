//! The `bots` row type and its codec.

use rusqlite::Row;
use rusqlite::types::Type;
use zaun_community_protocol::command::object::{BotKind, BotSource, BotState, Grants, SourceKind};
use zaun_community_protocol::ids::{BotId, MemberId, PublisherId, RoleId};

use crate::repo::sql;

/// A `bots` row, without its community.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BotRow {
    /// The installation.
    pub bot_id: BotId,
    /// Its member.
    pub member_id: MemberId,
    /// The managed role (hosted bots).
    pub role_id: Option<RoleId>,
    /// Hosted or external.
    pub kind: BotKind,
    /// From the package, or the name of an external bot.
    pub app_id: String,
    /// Display name.
    pub name: String,
    /// From the manifest.
    pub description: Option<String>,
    /// Package version; `""` for an external bot.
    pub version: String,
    /// The pinned publisher.
    pub publisher: Option<PublisherId>,
    /// Signed package.
    pub signed: bool,
    /// The running package.
    pub package_sha3: Option<[u8; 32]>,
    /// The version before, for rollback.
    pub previous_sha3: Option<[u8; 32]>,
    /// An update waiting for grants.
    pub pending_sha3: Option<[u8; 32]>,
    /// The running version's manifest JSON.
    pub manifest: Option<String>,
    /// The waiting update's manifest JSON.
    pub pending_manifest: Option<String>,
    /// Effective grants.
    pub grants: Grants,
    /// Running state.
    pub state: BotState,
    /// Install time, ms.
    pub installed_at: u64,
    /// The owner who installed it; `None` for the operator.
    pub installed_by: Option<MemberId>,
    /// Last package change, ms.
    pub updated_at: u64,
    /// Last grant change, ms.
    pub granted_at: u64,
    /// Where the running package came from, as the host decided; `None` for rows from before
    /// sources were recorded.
    pub source: Option<BotSource>,
    /// The source of the update waiting in `pending_approval`.
    pub pending_source: Option<BotSource>,
}

/// The stored name of `kind`.
pub(super) const fn source_kind_str(kind: SourceKind) -> &'static str {
    match kind {
        SourceKind::Official => "official",
        SourceKind::Community => "community",
        SourceKind::ThirdParty => "third_party",
        SourceKind::Direct => "direct",
    }
}

/// A stored kind; one this build does not know reads as `direct`, as on the wire.
fn parse_source_kind(text: &str) -> SourceKind {
    [
        SourceKind::Official,
        SourceKind::Community,
        SourceKind::ThirdParty,
    ]
    .into_iter()
    .find(|k| source_kind_str(*k) == text)
    .unwrap_or(SourceKind::Direct)
}

/// `(kind, registry_id, registry_name)` columns of `source`.
pub(super) fn source_columns(
    source: Option<&BotSource>,
) -> (Option<&'static str>, Option<Vec<u8>>, Option<String>) {
    match source {
        None => (None, None, None),
        Some(s) => (
            Some(source_kind_str(s.kind)),
            s.registry_id.map(|id| id.as_bytes().to_vec()),
            s.registry_name.clone(),
        ),
    }
}

fn source_at(row: &Row<'_>, idx: usize) -> rusqlite::Result<Option<BotSource>> {
    let kind: Option<String> = row.get(idx)?;
    Ok(match kind {
        None => None,
        Some(k) => Some(BotSource {
            kind: parse_source_kind(&k),
            registry_id: sql::opt_id(row, idx + 1)?,
            registry_name: row.get(idx + 2)?,
        }),
    })
}

pub(super) const fn kind_str(k: BotKind) -> &'static str {
    match k {
        BotKind::Hosted => "hosted",
        BotKind::External => "external",
    }
}

pub(super) const fn state_str(s: BotState) -> &'static str {
    match s {
        BotState::Enabled => "enabled",
        BotState::Disabled => "disabled",
        BotState::PendingApproval => "pending_approval",
        BotState::Crashed => "crashed",
    }
}

fn parse_kind(t: &str) -> Option<BotKind> {
    [BotKind::Hosted, BotKind::External]
        .into_iter()
        .find(|k| kind_str(*k) == t)
}

fn parse_state(t: &str) -> Option<BotState> {
    [
        BotState::Enabled,
        BotState::Disabled,
        BotState::PendingApproval,
        BotState::Crashed,
    ]
    .into_iter()
    .find(|s| state_str(*s) == t)
}

fn hash(row: &Row<'_>, idx: usize) -> rusqlite::Result<Option<[u8; 32]>> {
    let blob: Option<Vec<u8>> = row.get(idx)?;
    blob.map(|b| {
        <[u8; 32]>::try_from(b.as_slice()).map_err(|_| sql::decode_error(idx, Type::Blob, "hash"))
    })
    .transpose()
}

pub(super) fn decode(row: &Row<'_>) -> rusqlite::Result<BotRow> {
    decode_at(row, 0)
}

pub(super) fn decode_at(row: &Row<'_>, o: usize) -> rusqlite::Result<BotRow> {
    let grants: String = row.get(o + 15)?;
    Ok(BotRow {
        bot_id: sql::id(row, o)?,
        member_id: sql::id(row, o + 1)?,
        role_id: sql::opt_id(row, o + 2)?,
        kind: sql::text(row, o + 3, parse_kind)?,
        app_id: row.get(o + 4)?,
        name: row.get(o + 5)?,
        description: row.get(o + 6)?,
        version: row.get(o + 7)?,
        publisher: sql::opt_id(row, o + 8)?,
        signed: row.get(o + 9)?,
        package_sha3: hash(row, o + 10)?,
        previous_sha3: hash(row, o + 11)?,
        pending_sha3: hash(row, o + 12)?,
        manifest: row.get(o + 13)?,
        pending_manifest: row.get(o + 14)?,
        grants: serde_json::from_str(&grants)
            .map_err(|_| sql::decode_error(o + 15, Type::Text, "grants"))?,
        state: sql::text(row, o + 16, parse_state)?,
        installed_at: sql::uint(row, o + 17)?,
        installed_by: sql::opt_id(row, o + 18)?,
        updated_at: sql::uint(row, o + 19)?,
        granted_at: sql::uint(row, o + 20)?,
        source: source_at(row, o + 21)?,
        pending_source: source_at(row, o + 24)?,
    })
}
