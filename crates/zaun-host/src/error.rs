//! Why the host could not start or run.

use zaun_community_engine::db::DbError;
use zaun_community_engine::export::{ExportError, ImportError};
use zaun_community_engine::{EngineError, PurgeError};

use crate::bundle::BundleError;
use crate::keys::private_file::PrivateFileError;

use crate::config::ConfigError;
use crate::keys::keyfile::KeyFileError;
use crate::keys::passphrase::PassphraseError;
use crate::lock::LockError;
use crate::transport::TransportError;

/// A host failure. Messages carry paths, ids and codes, never secrets or links.
#[derive(Debug, thiserror::Error)]
pub enum HostError {
    /// The bot runtime failed (ADR-0019).
    #[error("bots: {0}")]
    Bots(String),
    /// The configuration is invalid.
    #[error(transparent)]
    Config(#[from] ConfigError),
    /// The host key file is missing or unsafe.
    #[error(transparent)]
    Key(#[from] KeyFileError),
    /// The store passphrase is missing or unsafe.
    #[error(transparent)]
    Passphrase(#[from] PassphraseError),
    /// Another host holds the store.
    #[error(transparent)]
    Lock(#[from] LockError),
    /// The engine did not open.
    #[error("engine: {0}")]
    Engine(#[from] EngineError),
    /// The SimpleX client failed.
    #[error("SimpleX: {0}")]
    Transport(#[from] TransportError),
    /// The TURN credentials file is missing, too open or too large.
    #[error("voice.ice_credentials_file: {0}")]
    IceCredentials(PrivateFileError),
    /// The TURN shared-secret file is missing, too open or too large.
    #[error("voice.turn_secret_file: {0}")]
    TurnSecret(PrivateFileError),
    /// The host configuration is unusable (for example, no SMP server).
    #[error("{0}")]
    Invalid(&'static str),
    /// A thread could not be started.
    #[error("cannot start a thread: {0}")]
    Thread(std::io::Error),
    /// The engine thread stopped unexpectedly.
    #[error("the engine thread stopped")]
    EngineStopped,
    /// A secret file (for example a bundle passphrase) is missing or unsafe.
    #[error(transparent)]
    SecretFile(#[from] PrivateFileError),
    /// The bundle file could not be written or read.
    #[error("bundle: {0}")]
    Bundle(#[from] BundleError),
    /// The export failed; the bundle file was removed.
    #[error("export: {0}")]
    Export(#[from] ExportError),
    /// The import failed; nothing was written.
    #[error("import: {0}")]
    Import(#[from] ImportError),
    /// The purge failed; nothing was deleted.
    #[error("purge: {0}")]
    Purge(#[from] PurgeError),
    /// `host.db` could not be compacted.
    #[error("host.db: {0}")]
    Db(#[from] DbError),
    /// `zaun-host dev` could not start or go on (its folder, the bot file, the session).
    #[error("dev: {0}")]
    Dev(String),
    /// The running host refused a `zaun-host bot` request.
    #[error("bot control: {0}")]
    Control(String),
    /// A self-update step failed (ADR-0021).
    #[error("update: {0}")]
    Update(#[from] crate::update::UpdateError),
    /// A file in the data directory could not be read or written.
    #[error("{path}: {source}")]
    Io {
        /// The file.
        path: std::path::PathBuf,
        /// The cause.
        source: std::io::Error,
    },
}
