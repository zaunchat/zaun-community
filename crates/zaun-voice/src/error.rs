//! What can go wrong in voice.

/// A voice failure; texts never name an address, key or secret.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum Error {
    /// The stay could not start or went wrong (keys, media policy, relay, threads).
    #[error("voice: {0}")]
    Voice(String),
    /// An audio resource could not be read.
    #[error("audio: {0}")]
    Audio(String),
    /// The host refused or did not answer.
    #[error("host: {0}")]
    Host(String),
}

/// A voice result.
pub type Result<T> = std::result::Result<T, Error>;
