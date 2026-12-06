//! `zaun-host purge` and `zaun-host compact` (schema.md "Deleting a community"). Both take the
//! store lock, so they refuse while `run` is serving.

use std::path::Path;

use zaun_community_protocol::ids::CommunityId;

use super::migrate::engine;
use crate::config::FileConfig;
use crate::error::HostError;
use crate::files::FOLDER;

/// Removes `dir` and everything in it; absent is fine.
fn remove_tree(dir: &Path) -> Result<bool, HostError> {
    match std::fs::remove_dir_all(dir) {
        Ok(()) => Ok(true),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(source) => Err(HostError::Io {
            path: dir.to_owned(),
            source,
        }),
    }
}

/// `zaun-host purge --community ID --yes`: deletes the community's rows, its stored
/// attachment files and its bots' storage, then compacts `host.db`.
pub(super) fn purge(config: &FileConfig, community: &str, yes: bool) -> Result<(), HostError> {
    let c = CommunityId::from_b64(community)
        .map_err(|_| HostError::Invalid("--community is not a community id"))?;
    if !yes {
        return Err(HostError::Invalid(
            "purge deletes the community, its history and files for good: add --yes",
        ));
    }
    let layout = config.layout();
    let (_lock, mut engine) = engine(config)?;
    let summary = engine.purge_community(c)?;
    // The rows are gone; the files follow. A failure here leaves files no row names, which a
    // second purge cannot find, so it is reported with the paths to remove by hand.
    let files = layout.simplex_dir().join(FOLDER).join(c.to_b64());
    remove_tree(&files)?;
    for bot in &summary.bots {
        remove_tree(&layout.bots_dir().join(bot.to_b64()))?;
    }
    say!("purged community {}", c.to_b64());
    say!(
        "  {} rows, {} bot(s) with their storage, its attachment files",
        summary.rows,
        summary.bots.len()
    );
    if summary.compacted {
        say!("  host.db compacted, its WAL emptied");
    } else {
        say!("  WARNING: another process was reading host.db; run `zaun-host compact` next");
    }
    say!(
        "  copies members already received, and files on the XFTP servers until they expire, are not reachable from here"
    );
    Ok(())
}

/// `zaun-host compact`: `VACUUM` and a truncated WAL.
pub(super) fn compact(config: &FileConfig) -> Result<(), HostError> {
    let db = config.layout().host_db();
    let size = |p: &Path| std::fs::metadata(p).map_or(0, |m| m.len());
    let wal = db.with_extension("db-wal");
    let before = size(&db) + size(&wal);
    let (_lock, mut engine) = engine(config)?;
    engine.compact()?;
    drop(engine);
    say!(
        "compacted {}: {before} bytes before, {} after (with its WAL)",
        db.display(),
        size(&db) + size(&wal)
    );
    Ok(())
}
