//! Relay-only attachments at the host (specification §8.5): the check of a member's sender
//! description the engine asks for, and the names the SimpleX client keeps adopted uploads
//! under. The bytes of a relay-only file never reach the host, except when a member keeps it.
//!
//! # Security
//!
//! A sender description holds the keys that add recipients to the member's upload and delete
//! it, so whoever holds it controls the file on the servers. The host takes it only over the
//! member's post-quantum connection, keeps it sealed under the host secret in `host.db` (and
//! in the client's sealed store once adopted), never logs it, and hands each reader a
//! recipient of its own. Every replica must be on one of the host's file servers, so the host
//! never contacts a server its operator did not choose, and the chunks must add up to no more
//! than the host's limit (and the declared size) can encrypt to.

use simplex_client::xftp::description::{FileDescription, Party};
use simplex_client::xftp::{MAX_HEADER_LEN, XftpServer, encrypted_size};
use zaun_community_engine::transport::FileRef;
use zaun_community_engine::{RelayQuery, RelayRefusal};
use zaun_community_protocol::ids::{AttachmentId, CommunityId};

/// What a relay-only upload's adopted name starts with.
const PREFIX: &str = "zaun-relay/";

/// The name the client keeps `file`'s adopted upload under: apart from the host's own
/// uploads ([`super::upload_name`]), so keeping a file never touches the member's upload.
#[must_use]
pub fn relay_name(file: FileRef) -> String {
    format!("{PREFIX}{}", file.relative_path())
}

/// The file a relay upload's name names.
#[must_use]
pub fn relay_of(name: &str) -> Option<FileRef> {
    let (c, a) = name.strip_prefix(PREFIX)?.split_once('/')?;
    Some(FileRef {
        community: CommunityId::from_b64(c).ok()?,
        attachment: AttachmentId::from_b64(a).ok()?,
    })
}

/// The engine's relay check: a sender description of one file, every replica on a listed
/// server, and within the encrypted size of both the limit and the declared size.
///
/// # Errors
/// [`RelayRefusal`] says why.
pub fn check(q: &RelayQuery<'_>) -> Result<(), RelayRefusal> {
    let fd = FileDescription::parse_valid(q.description).map_err(|_| RelayRefusal::Malformed)?;
    if fd.party != Party::Sender || fd.redirect.is_some() || fd.chunks.is_empty() {
        return Err(RelayRefusal::Malformed);
    }
    let listed: Vec<XftpServer> = q
        .file_servers
        .iter()
        .filter_map(|s| s.parse::<XftpServer>().ok())
        .map(|s| s.without_auth())
        .collect();
    let mut replicas = fd.chunks.iter().flat_map(|c| &c.replicas);
    if !replicas.all(|r| listed.contains(&r.server.without_auth())) {
        return Err(RelayRefusal::Server);
    }
    let bound = |plain: u64| encrypted_size(plain.saturating_add(MAX_HEADER_LEN));
    if fd.size > bound(q.max_bytes) || fd.size > bound(q.size) {
        return Err(RelayRefusal::TooLarge);
    }
    Ok(())
}

/// The largest encrypted file a relay-only attachment of `size` bytes may be.
#[must_use]
pub fn max_encrypted(size: u64) -> u64 {
    encrypted_size(size.saturating_add(MAX_HEADER_LEN))
}

#[cfg(test)]
#[path = "relay_tests.rs"]
mod tests;
