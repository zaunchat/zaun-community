//! Which tables a bundle carries, in dependency order, and how each one is read and written.
//!
//! Every exported table has a `community_id` column; only that community's rows are read, and
//! an import refuses any row of another community. Host-local tables stay behind:
//! connections, the outbox, idempotency records, rate counters, transfer slots and trash, the
//! experimental public distribution, and `host_meta`.

use rusqlite::Connection;

/// How a table is handled besides copying its rows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// Copied as is.
    Plain,
    /// `event_id` is host-local: the importer assigns new ids and maps the old ones.
    Events,
    /// `event_id` refers to `events`: mapped to the importer's ids.
    MemberStream,
    /// `seq` is host-local and left out; rows keep their order.
    Audit,
    /// Kept files whose bytes the exporter still has (each one's bytes follow the tables),
    /// relay-only ones with their description, and expired ones; uploads in progress stay
    /// behind.
    Attachments,
    /// `bytes` (a bot package, up to 64 MiB) travels empty; the package's bytes follow the
    /// attachments' in package chunks.
    Packages,
    /// Custom emoji and stickers (§8.16), and member avatars (§8.3): each row carries its
    /// image (at most 1 MiB) in a bundle-only `image` column, from and to the expression store.
    Expressions,
}

/// The exported tables, parents before children. An import must see them in this order.
pub const TABLES: &[(&str, Kind)] = &[
    ("communities", Kind::Plain),
    ("community_descriptor_history", Kind::Plain),
    ("community_delegation_history", Kind::Plain),
    ("members", Kind::Plain),
    ("roles", Kind::Plain),
    ("member_roles", Kind::Plain),
    ("channels", Kind::Plain),
    ("channel_history_policies", Kind::Plain),
    ("member_channel_floor", Kind::Plain),
    ("permission_overwrites", Kind::Plain),
    ("invites", Kind::Plain),
    ("invite_roles", Kind::Plain),
    ("bans", Kind::Plain),
    ("messages", Kind::Plain),
    // Pins (§8.5) after their messages and members.
    ("message_pins", Kind::Plain),
    ("attachments", Kind::Attachments),
    ("reactions", Kind::Plain),
    ("events", Kind::Events),
    ("channel_counters", Kind::Plain),
    ("member_counters", Kind::Plain),
    ("member_stream", Kind::MemberStream),
    ("delivery_state", Kind::Plain),
    ("slowmode_state", Kind::Plain),
    ("community_icons", Kind::Plain),
    ("admission_policy", Kind::Plain),
    ("membership_requests", Kind::Plain),
    ("lockdowns", Kind::Plain),
    ("voice_moderation", Kind::Plain),
    ("reports", Kind::Plain),
    ("report_evidence", Kind::Plain),
    ("audit_log", Kind::Audit),
    // Bots (ADR-0019): packages before the bots that name them, commands after.
    ("bot_packages", Kind::Packages),
    ("bots", Kind::Plain),
    ("app_commands", Kind::Plain),
    // Who may use them (§8.14 "Command permissions"), by command id and bot-wide.
    ("command_permissions", Kind::Plain),
    // Settings' values, secrets included: the bundle is encrypted.
    ("bot_config", Kind::Plain),
    // Direct messages (§8.15): after their channels and members.
    ("dm_channels", Kind::Plain),
    ("member_settings", Kind::Plain),
    // Direct-message requests between members (§8.15.1) and their block lists.
    ("dm_requests", Kind::Plain),
    ("dm_blocks", Kind::Plain),
    // Custom status text (§8.3) goes with its member; live presence is never stored.
    ("member_status", Kind::Plain),
    // Custom emoji and stickers (§8.16), with their images; the stickers messages show.
    ("expressions", Kind::Expressions),
    ("message_stickers", Kind::Plain),
    // Member avatars (§8.3), each with its image as an expression row carries its own.
    ("member_avatars", Kind::Expressions),
    // Bios, banners and the community's pictures (§8.3 "Profiles", §8.1), the pictures with
    // their images.
    ("member_bios", Kind::Plain),
    ("member_banners", Kind::Expressions),
    ("community_pictures", Kind::Expressions),
    // AutoMod rules (§8.17); their revision counter is host-local.
    ("automod_rules", Kind::Plain),
    // Encrypted channels (§8.18): the groups' public state after their channels, members
    // and key packages after their members. Nothing here is a secret.
    ("e2ee_groups", Kind::Plain),
    ("e2ee_group_members", Kind::Plain),
    ("e2ee_trees", Kind::Plain),
    ("e2ee_key_packages", Kind::Plain),
];

/// Tables that never leave the host.
pub const HOST_LOCAL: &[&str] = &[
    "host_meta",
    "connections",
    "outbox",
    "idempotency",
    "rate_counters",
    "public_distribution",
    "public_events",
    "attachment_trash",
    // An upload in progress, and images waiting to be deleted (§8.16).
    "expression_uploads",
    "expression_trash",
    "avatar_uploads",
    "banner_uploads",
    "community_icon_uploads",
    "community_banner_uploads",
    "attachment_sends",
    // Stays in voice channels end with the connection (and on every restart).
    "voice_participants",
    // Interactions live 15 minutes and end with the host they started on (§8.14).
    "interactions",
    // Bots' log entries are operational: they stay with the host that ran the bot (§8.13).
    "bot_logs",
    // The search index (migration 0025) is derived from `messages`: an import rebuilds it, as
    // the importing host's triggers index each message it inserts.
    "message_search",
    "message_fts",
    "message_fts_config",
    "message_fts_data",
    "message_fts_docsize",
    "message_fts_idx",
    // AutoMod's rule revisions key the host's compiled rules (§8.17); an import starts at 0.
    "automod_revisions",
];

/// Sealed columns (migration 0015, [`crate::db::secrets`]) as `(table, plaintext column,
/// sealed column)`. A bundle leaves the sealed column out and carries the opened value in the
/// plaintext one: sealed under this host's key it would be of no use to the next host, and the
/// bundle is encrypted. The importer seals it again under its own key before committing.
const SEALED: &[(&str, &str, &str)] = &[
    ("bots", "member_secret", "member_secret_sealed"),
    ("bot_config", "value", "sealed"),
    ("attachments", "relay_sender", "relay_sender_sealed"),
];

/// The expression reading `column` of `table` for a bundle.
fn exported(table: &str, column: &str) -> String {
    let opened = match (table, column) {
        ("bot_packages", "bytes") => return "X'' AS bytes".to_owned(),
        // A keep in progress stays behind with this host: the next one has not fetched it.
        ("attachments", "accepted") => return "0 AS accepted".to_owned(),
        ("attachments", "keeper_id") => return "NULL AS keeper_id".to_owned(),
        ("attachments", "relay_sender") => {
            "CAST(zaun_unseal('attachment_sender', community_id, attachment_id, '', \
             relay_sender_sealed) AS TEXT)"
        }
        (
            "expressions" | "member_avatars" | "member_banners" | "community_pictures",
            super::expressions::IMAGE,
        ) => {
            return "X'' AS image".to_owned();
        }
        ("bots", "member_secret") => {
            "zaun_unseal('member_secret', community_id, bot_id, '', member_secret_sealed)"
        }
        ("bot_config", "value") => {
            "CAST(zaun_unseal('bot_config', community_id, bot_id, key, sealed) AS TEXT)"
        }
        _ => return column.to_owned(),
    };
    format!("coalesce({column}, {opened}) AS {column}")
}

/// The position of `table` in [`TABLES`].
#[must_use]
pub fn index(table: &str) -> Option<(usize, Kind)> {
    TABLES
        .iter()
        .position(|(t, _)| *t == table)
        .map(|i| (i, TABLES[i].1))
}

/// The columns a bundle carries for `table`, in the table's own order: all of them except
/// `audit_log.seq` and the sealed columns.
///
/// # Errors
/// SQLite errors.
pub fn columns(conn: &Connection, table: &str, kind: Kind) -> rusqlite::Result<Vec<String>> {
    let mut stmt = conn.prepare(&format!("SELECT name FROM pragma_table_info('{table}')"))?;
    let names = stmt.query_map([], |r| r.get::<_, String>(0))?;
    let mut out = Vec::new();
    for name in names {
        let name = name?;
        let sealed = SEALED.iter().any(|(t, _, col)| *t == table && *col == name);
        if !(kind == Kind::Audit && name == "seq") && !sealed {
            out.push(name);
        }
    }
    if kind == Kind::Expressions {
        out.push(super::expressions::IMAGE.to_owned());
    }
    Ok(out)
}

/// The `SELECT` reading one community's rows of `table` in a stable order.
#[must_use]
pub fn select(table: &str, kind: Kind, columns: &[String]) -> String {
    let filter = if kind == Kind::Attachments {
        " AND state IN ('stored', 'relay', 'expired')"
    } else {
        ""
    };
    let read: Vec<String> = columns.iter().map(|c| exported(table, c)).collect();
    format!(
        "SELECT {} FROM {table} WHERE community_id = ?1{filter} ORDER BY rowid",
        read.join(", ")
    )
}

/// The `INSERT` writing a row of `table` with `columns`.
#[must_use]
pub fn insert(table: &str, columns: &[String]) -> String {
    let marks = vec!["?"; columns.len()].join(", ");
    format!(
        "INSERT INTO {table} ({}) VALUES ({marks})",
        columns.join(", ")
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    #[test]
    fn every_table_is_exported_or_host_local_and_every_exported_one_is_per_community() {
        let dir = tempfile::tempdir().unwrap();
        let db = crate::db::Writer::open(&dir.path().join("host.db")).unwrap();
        let conn = db.conn();
        let mut stmt = conn
            .prepare(
                "SELECT name FROM sqlite_master WHERE type = 'table' AND name NOT LIKE 'sqlite_%'",
            )
            .unwrap();
        let all: BTreeSet<String> = stmt
            .query_map([], |r| r.get(0))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap();
        let mut covered: BTreeSet<String> = TABLES.iter().map(|(t, _)| (*t).to_owned()).collect();
        covered.extend(HOST_LOCAL.iter().map(|t| (*t).to_owned()));
        assert_eq!(
            all, covered,
            "a new table must be exported or listed as host-local"
        );
        for (t, kind) in TABLES {
            let cols = columns(conn, t, *kind).unwrap();
            assert!(cols.iter().any(|c| c == "community_id"), "{t}");
        }
        let audit = columns(conn, "audit_log", Kind::Audit).unwrap();
        assert!(!audit.iter().any(|c| c == "seq"));
        let events = columns(conn, "events", Kind::Events).unwrap();
        assert_eq!(events.first().map(String::as_str), Some("event_id"));
    }
}
