//! `export` and `import`: moving a community to another host (ADR-0013, `hosting.md`
//! "Moving a community"). Both take the store lock, so they refuse while `run` is serving,
//! and the bundle file is encrypted with a passphrase read from a mode-0600 file.
//!
//! What both share: the bundle passphrase, and the engine opened under the store lock.

use std::path::Path;
use std::sync::Arc;

use zaun_community_engine::clock::SystemClock;
use zaun_community_engine::{Engine, EngineConfig, HostKeys};
use zeroize::Zeroizing;

use crate::keys::{keyfile, private_file, secret_file};
use crate::prelude::*;

/// Longest bundle passphrase file, in bytes.
const PASSPHRASE_FILE_MAX: usize = 1024;

/// The bundle passphrase: the file's bytes without one trailing newline.
pub(super) fn passphrase(path: &Path) -> Result<Zeroizing<Vec<u8>>, HostError> {
    let mut bytes = private_file::read(path, PASSPHRASE_FILE_MAX)?;
    if bytes.last() == Some(&b'\n') {
        bytes.pop();
        if bytes.last() == Some(&b'\r') {
            bytes.pop();
        }
    }
    Ok(bytes)
}

/// The store lock (so `run` is not serving) and the engine on `host.db`, as this host: its
/// key files are where `[keys]` says (`secret.key` is made when a host from before it has
/// none, as `run` would).
pub(super) fn engine(config: &FileConfig) -> Result<(StoreLock, Engine), HostError> {
    let layout = config.layout();
    let lock = StoreLock::acquire(&layout.simplex_dir())?;
    let keys = HostKeys {
        host: keyfile::load(&config.host_key_file)?,
        secret: secret_file::load_or_create(&config.secret_key_file)?,
    };
    let mut engine = Engine::open(
        &layout.host_db(),
        keys,
        EngineConfig::default(),
        Arc::new(SystemClock),
    )?;
    engine.set_expression_store(Box::new(crate::files::ExpressionFiles::new(
        &layout.simplex_dir(),
    )));
    Ok((lock, engine))
}
