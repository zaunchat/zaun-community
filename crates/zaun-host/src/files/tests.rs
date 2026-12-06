use std::fs;
use std::path::Path;

use zaun_community_engine::transport::FileRef;
use zaun_community_protocol::crypto::content_hash;
use zaun_community_protocol::ids::{AttachmentId, CommunityId};

use super::{FOLDER, Files};

fn file() -> FileRef {
    FileRef {
        community: CommunityId::from_bytes([7; 32]),
        attachment: AttachmentId::from_bytes([9; 16]),
    }
}

#[test]
fn a_received_file_moves_in_private_and_measured_and_is_removed() {
    let dir = tempfile::tempdir().unwrap();
    let files = Files::new(dir.path());
    let incoming = dir.path().join("files");
    fs::create_dir_all(&incoming).unwrap();
    let from = incoming.join("cat.png");
    fs::write(&from, b"meow").unwrap();
    let (size, hash) = files.take_in(&from, file()).unwrap();
    assert_eq!((size, hash), (4, content_hash(b"meow")));
    assert!(!from.exists());
    let at = files.path(file());
    assert!(at.starts_with(dir.path().join(FOLDER)));
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = fs::metadata(&at).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600);
    }
    files.remove(file()).unwrap();
    assert!(!at.exists());
    files.remove(file()).unwrap();
}

#[test]
fn transfers_are_remembered_once() {
    let files = Files::new(Path::new("/nowhere"));
    files.expect(1, 2, file());
    assert_eq!(files.arrived(1, 2), Some(file()));
    assert_eq!(files.arrived(1, 2), None);
    files.sending(3, file());
    assert_eq!(files.sent(3, file().attachment), Some(file()));
    assert_eq!(files.sent(3, file().attachment), None);
}

#[test]
fn a_refused_download_send_ends_whichever_comes_first() {
    let files = Files::new(Path::new("/nowhere"));
    files.sending(3, file());
    assert!(!files.sent_as(3, file(), 41));
    assert_eq!(files.refused(40), None, "another send");
    assert_eq!(files.refused(41), Some((3, file())));
    assert_eq!(files.sent(3, file().attachment), None);
    // The refusal before the handle is recorded.
    files.sending(3, file());
    assert_eq!(files.refused(42), None);
    assert!(files.sent_as(3, file(), 42));
    assert_eq!(files.sent(3, file().attachment), None);
}
