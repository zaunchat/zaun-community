//! A bot's file upload: `attachment.upload`, then the bytes written where the engine asks,
//! as the SimpleX adapter does for a member's file.

use std::path::Path;

use crossbeam_channel::Sender;
use zaun_community_protocol::crypto;

use super::link::Answer;

/// The bytes of an upload between `attachment.upload` and the engine's `ReceiveFile`.
pub(super) struct PendingUpload {
    pub(super) bytes: Vec<u8>,
    pub(super) reply: Sender<Answer>,
    /// Set once `attachment.upload` answered.
    pub(super) attachment_id: Option<String>,
}

/// The `attachment.upload` body for `bytes`.
pub(super) fn declare(name: &str, mime: &str, bytes: &[u8]) -> String {
    let hash = crypto::content_hash(bytes);
    serde_json::json!({
        "name": name,
        "size": bytes.len(),
        "mime": mime,
        "sha3_256": zaun_community_protocol::b64::encode(&hash),
        // A hosted bot runs on the host and has no file servers: its files are kept.
        "keep": true,
    })
    .to_string()
}

/// Writes the bytes to the engine's path, readable by the host's user only (as a member's
/// received file); returns size and SHA3-256.
pub(super) fn store(path: &Path, bytes: &[u8]) -> std::io::Result<(u64, [u8; 32])> {
    use std::io::Write;
    use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o600)
        .open(path)?;
    file.set_permissions(std::fs::Permissions::from_mode(0o600))?;
    file.write_all(bytes)?;
    let size = u64::try_from(bytes.len()).unwrap_or(u64::MAX);
    Ok((size, crypto::content_hash(bytes)))
}

/// The caption the engine matches for attachment `id`.
pub(super) fn caption(id: &str) -> String {
    format!("zaun-attachment:{id}")
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::PermissionsExt;

    #[test]
    fn an_upload_is_written_for_the_hosts_user_only() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a").join("file");
        let (size, _) = super::store(&path, b"bytes").unwrap();
        assert_eq!(size, 5);
        let mode = std::fs::metadata(&path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600);
        assert_eq!(std::fs::read(&path).unwrap(), b"bytes");
    }
}
