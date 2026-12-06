//! The daemon's host key and store passphrase, as
//! [`HostConfig::from_file`](crate::HostConfig::from_file) loads them.

use zaun_community_protocol::crypto::SecretKey;

use super::keyfile;
use super::passphrase::Passphrase;
use crate::config::FileConfig;
use crate::error::HostError;

/// The host key from `[keys] host_key_file`, then the store passphrase as
/// [`Passphrase::resolve`] finds it.
///
/// # Errors
/// [`HostError`] when the key or the passphrase is missing or unsafe.
pub(crate) fn load(file: &FileConfig) -> Result<(SecretKey, Passphrase), HostError> {
    let key = keyfile::load(&file.host_key_file)?;
    let (passphrase, _) = Passphrase::resolve(file)?;
    Ok((key, passphrase))
}
