//! `zaun-host id`: prints the host id and public key. Read-only and safe while the daemon
//! runs; never prints the secret key.

use zaun_community_protocol::b64;
use zaun_community_protocol::crypto::host_id;

use crate::cli::say::say;
use crate::config::FileConfig;
use crate::error::HostError;
use crate::keys::keyfile;

/// Prints the host id and public key (base64url), for owners creating a delegation.
pub(super) fn id(config: &FileConfig) -> Result<(), HostError> {
    let key = keyfile::load(&config.host_key_file)?;
    let public = key.public_key();
    drop(key);
    say!("host_id: {}", host_id(&public).to_b64());
    say!("public_key: {}", b64::encode(public.as_bytes()));
    Ok(())
}
