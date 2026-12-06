//! `zaun-host compact`: `VACUUM` `host.db` and truncate its WAL, with the host stopped.

use std::path::Path;

use super::store::engine;
use crate::cli::say::say;
use crate::config::FileConfig;
use crate::error::HostError;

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
