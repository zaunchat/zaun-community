//! A bot's attachment download (zaun:bot 1.1.0): `attachment.download` on its connection,
//! whose permission checks are the engine's, then the engine's `SendFile` for that
//! connection is served here from the host's stored copy instead of the transport.

use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

use crossbeam_channel::Sender;

/// What a bot's download gets: the file's size and the bytes read, or an error object.
pub type Fetched = Result<(u64, Vec<u8>), String>;

/// A download between `attachment.download`'s answer and the engine's `SendFile`.
pub(super) struct PendingDownload {
    pub(super) reply: Sender<Fetched>,
    pub(super) offset: u64,
    pub(super) max: u64,
}

/// The `UNSUPPORTED{reason: relay_only}` refusal: the host keeps no copy of the file.
pub(super) fn relay_only() -> String {
    serde_json::json!({
        "code": "UNSUPPORTED",
        "message": "the host keeps no copy of this file",
        "reason": "relay_only",
    })
    .to_string()
}

/// Up to `max` bytes of the file at `path` from `offset`, and its size.
pub(super) fn read_range(path: &Path, offset: u64, max: u64) -> std::io::Result<(u64, Vec<u8>)> {
    let mut file = std::fs::File::open(path)?;
    let size = file.metadata()?.len();
    if offset >= size {
        return Ok((size, Vec::new()));
    }
    file.seek(SeekFrom::Start(offset))?;
    let mut bytes = Vec::new();
    file.take(max.min(size - offset)).read_to_end(&mut bytes)?;
    Ok((size, bytes))
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_range_is_read_from_its_offset_and_stops_at_the_end() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("f");
        std::fs::write(&path, b"0123456789").unwrap();
        assert_eq!(
            super::read_range(&path, 0, 4).unwrap(),
            (10, b"0123".to_vec())
        );
        assert_eq!(
            super::read_range(&path, 8, 4).unwrap(),
            (10, b"89".to_vec())
        );
        assert_eq!(super::read_range(&path, 12, 4).unwrap(), (10, Vec::new()));
    }
}
