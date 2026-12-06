//! [`HttpError`]: why a bot's request failed.

/// Why a request was not made or failed.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum HttpError {
    /// The host is not in the bot's grant.
    #[error("host {0} is not granted")]
    NotGranted(String),
    /// The name resolved to a non-public address.
    #[error("refused address")]
    RefusedAddress,
    /// Not an `https://` URL, or malformed.
    #[error("invalid url")]
    InvalidUrl,
    /// Took too long.
    #[error("timeout")]
    Timeout,
    /// The body exceeded the limit.
    #[error("response too large")]
    TooLarge,
    /// Anything else (TLS, connection, protocol).
    #[error("transport: {0}")]
    Transport(String),
}
