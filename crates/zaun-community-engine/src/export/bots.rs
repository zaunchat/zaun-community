//! What an import does to the bots a bundle brings (`integration.md` section 7). A bundle is
//! signed by its owner's old host only, so nothing in it may say where a package came from:
//! every source is cleared, and every hosted package is checked again under this host's
//! policy. Every bot is imported disabled; one whose running package fails is counted, since
//! it will not start once enabled, and an update waiting for approval whose package fails is
//! dropped.

use rusqlite::Connection;
use zaun_community_protocol::command::object::{BotKind, BotState};
use zaun_community_protocol::crypto::content_hash;
use zaun_community_protocol::ids::CommunityId;
use zaun_community_protocol::signed::{SUPPORTED_WORLDS, parse_package, verify_package};

use crate::bot_policy::{BotPolicy, InstallPolicy};
use crate::repo::bots::{self, BotRow};

/// Whether the package stored under `sha3` may run as `row` on this host: its bytes hash to
/// `sha3`, it verifies (unsigned only when the operator allows it), it is the row's app and
/// publisher, its world runs here, and `install_policy` lets it in. An imported package has
/// no verified source, so `registries` refuses every one.
fn admits(
    tx: &Connection,
    c: CommunityId,
    row: &BotRow,
    sha3: [u8; 32],
    policy: &BotPolicy,
) -> rusqlite::Result<bool> {
    let Some(bytes) = bots::package(tx, c, sha3)? else {
        return Ok(false);
    };
    if content_hash(&bytes) != sha3 {
        return Ok(false);
    }
    let Ok(v) = parse_package(&bytes).and_then(|p| verify_package(p, policy.allow_unsigned)) else {
        return Ok(false);
    };
    let allowed = match &policy.install {
        InstallPolicy::Any => true,
        InstallPolicy::Registries => false,
        InstallPolicy::Publishers(keys) => v.publisher.is_some_and(|p| keys.contains(&p)),
    };
    Ok(allowed
        && v.header.app_id == row.app_id
        && v.publisher == row.publisher
        && SUPPORTED_WORLDS.contains(&v.header.world.as_str()))
}

/// Clears every bot source of community `c` and checks its hosted packages again. `policy`
/// is `None` when this host runs no bots: then nothing runs anyway, and only the sources are
/// cleared. Returns how many bots that were not disabled have a running package that fails
/// (the import then disables every bot).
///
/// # Errors
/// SQLite errors.
pub(super) fn settle(
    tx: &Connection,
    c: CommunityId,
    policy: Option<&BotPolicy>,
) -> rusqlite::Result<u64> {
    let mut disabled = 0;
    for mut row in bots::list(tx, c)? {
        row.source = None;
        row.pending_source = None;
        if let (Some(policy), BotKind::Hosted) = (policy, row.kind) {
            if let Some(p) = row.pending_sha3
                && !admits(tx, c, &row, p, policy)?
            {
                row.pending_sha3 = None;
                row.pending_manifest = None;
                if row.state == BotState::PendingApproval {
                    row.state = BotState::Enabled;
                }
            }
            let runs = match row.package_sha3 {
                Some(sha3) => admits(tx, c, &row, sha3, policy)?,
                None => false,
            };
            if !runs && row.state != BotState::Disabled {
                row.state = BotState::Disabled;
                disabled += 1;
            }
        }
        bots::save(tx, c, &row)?;
    }
    Ok(disabled)
}

#[cfg(test)]
#[path = "bots_tests.rs"]
mod tests;
