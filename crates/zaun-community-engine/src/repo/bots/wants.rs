//! Which events a bot asked for (specification §8.13 "Events").

use rusqlite::Connection;
use zaun_community_protocol::command::object::{BotState, Manifest, bot_events};
use zaun_community_protocol::ids::{CommunityId, MemberId};

/// Whether member `m` is a running bot (enabled, or with an update waiting for approval) that
/// gets events of `kind`: its manifest's `events` name it (or its group, or `*`) and its
/// capabilities allow it.
///
/// # Errors
/// SQLite errors.
pub fn wants_event(
    conn: &Connection,
    community: CommunityId,
    m: MemberId,
    kind: &str,
) -> rusqlite::Result<bool> {
    let Some(row) = crate::repo::bots::of_member(conn, community, m)? else {
        return Ok(false);
    };
    if !matches!(row.state, BotState::Enabled | BotState::PendingApproval) {
        return Ok(false);
    }
    let events = match (row.package_sha3, row.manifest.as_deref()) {
        (Some(sha3), Some(m)) => events_of(sha3, m),
        (None, Some(m)) => parse_events(m),
        _ => Vec::new(),
    };
    Ok(bot_events::wants(&events, &row.grants.capabilities, kind))
}

fn parse_events(manifest: &str) -> Vec<String> {
    serde_json::from_str::<Manifest>(manifest)
        .map(|m| m.events)
        .unwrap_or_default()
}

/// Packages kept in [`events_of`]'s cache before it starts over.
const CACHED_PACKAGES: usize = 1_024;

/// The `events` of the manifest of package `sha3`, parsed once per package: a package's
/// manifest never changes, and typing reaches this for every bot on every keystroke burst.
fn events_of(sha3: [u8; 32], manifest: &str) -> Vec<String> {
    use std::collections::HashMap;
    use std::sync::{Mutex, OnceLock};
    static CACHE: OnceLock<Mutex<HashMap<[u8; 32], Vec<String>>>> = OnceLock::new();
    let cache = CACHE.get_or_init(Mutex::default);
    if let Some(found) = cache.lock().ok().and_then(|c| c.get(&sha3).cloned()) {
        return found;
    }
    let events = parse_events(manifest);
    if let Ok(mut c) = cache.lock() {
        if c.len() >= CACHED_PACKAGES {
            c.clear();
        }
        c.insert(sha3, events.clone());
    }
    events
}
