use std::os::unix::fs::PermissionsExt;

use zeroize::Zeroizing;

use super::*;
use crate::keys::private_file::PrivateFileError;

#[test]
fn generated_passphrases_are_hex_and_round_trip_through_a_private_file() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("simplex.key");
    let p = Passphrase::generate().unwrap();
    assert_eq!(p.expose().len(), 64);
    assert!(p.expose().bytes().all(|b| b.is_ascii_hexdigit()));
    p.write_new(&path).unwrap();
    let mode = std::fs::metadata(&path).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode, 0o600);
    assert_eq!(Passphrase::read_file(&path).unwrap().expose(), p.expose());
    assert!(p.write_new(&path).is_err(), "never overwrites");
}

#[test]
fn a_world_readable_passphrase_file_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("simplex.key");
    Passphrase::generate().unwrap().write_new(&path).unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o644)).unwrap();
    assert!(matches!(
        Passphrase::read_file(&path),
        Err(PassphraseError::File(PrivateFileError::TooOpen { .. }))
    ));
}

#[test]
fn empty_passphrases_are_refused_and_debug_is_redacted() {
    assert!(Passphrase::new(Zeroizing::new("  ".into())).is_err());
    let p = Passphrase::new(Zeroizing::new("hunter2".into())).unwrap();
    assert!(!format!("{p:?}").contains("hunter2"));
}
