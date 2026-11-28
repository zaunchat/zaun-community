//! Why the host could not start or run.

use zaun_community_engine::EngineError;

use crate::config::ConfigError;
use crate::keyfile::KeyFileError;
use crate::lock::LockError;
use crate::passphrase::PassphraseError;
use crate::transport::TransportError;

/// A host failure. Messages carry paths, ids and codes, never secrets or links.
#[derive(Debug, thiserror::Error)]
pub enum HostError {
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
    IceCredentials(crate::private_file::PrivateFileError),
    /// The host configuration is unusable (for example, no SMP server).
    #[error("{0}")]
    Invalid(&'static str),
    /// A thread could not be started.
    #[error("cannot start a thread: {0}")]
    Thread(std::io::Error),
    /// The engine thread stopped unexpectedly.
    #[error("the engine thread stopped")]
    EngineStopped,
    /// A file in the data directory could not be read or written.
    #[error("{path}: {source}")]
    Io {
        /// The file.
        path: std::path::PathBuf,
        /// The cause.
        source: std::io::Error,
    },
}
