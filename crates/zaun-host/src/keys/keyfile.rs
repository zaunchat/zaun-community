//! The host signing key file `host.key`: the 64-byte composite secret key (specification §3.2),
//! mode 0600, refused when looser, zeroized after loading.

use std::path::Path;

use zaun_community_protocol::crypto::{SECRET_KEY_LEN, SecretKey};
use zeroize::Zeroizing;

use crate::keys::private_file::{self, PrivateFileError};

/// The host key file could not be made or used.
#[derive(Debug, thiserror::Error)]
pub enum KeyFileError {
    /// Creating, checking or reading the file failed.
    #[error(transparent)]
    File(#[from] PrivateFileError),
    /// The file is not exactly 64 bytes.
    #[error("{0} must hold exactly 64 bytes")]
    Length(String),
    /// The operating system's random source failed.
    #[error("the random number generator failed")]
    Rng,
}

/// Generates a fresh host key and writes it to `path` (mode 0600, never overwriting).
///
/// # Errors
/// [`KeyFileError`] when the file exists or cannot be written.
pub fn create(path: &Path) -> Result<SecretKey, KeyFileError> {
    let key = SecretKey::generate().map_err(|_| KeyFileError::Rng)?;
    private_file::create(path, key.expose_secret())?;
    Ok(key)
}

/// Loads the host key from `path`, refusing a file readable by group or others, a symbolic
/// link, and a file another user owns.
///
/// # Errors
/// [`KeyFileError`] when the file is missing, too open, a link, not ours or not 64 bytes.
pub fn load(path: &Path) -> Result<SecretKey, KeyFileError> {
    let bytes = private_file::read_owned(path, SECRET_KEY_LEN)?;
    let mut raw = Zeroizing::new([0u8; SECRET_KEY_LEN]);
    if bytes.len() != SECRET_KEY_LEN {
        return Err(KeyFileError::Length(path.display().to_string()));
    }
    raw.copy_from_slice(&bytes);
    // `bytes` and `raw` are zeroized when they drop; `SecretKey` zeroizes its own copy.
    Ok(SecretKey::from_bytes(&raw))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    #[test]
    fn create_writes_mode_0600_and_load_round_trips() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("host.key");
        let key = create(&path).unwrap();
        let mode = std::fs::metadata(&path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600);
        assert_eq!(std::fs::metadata(&path).unwrap().len(), 64);
        let loaded = load(&path).unwrap();
        assert_eq!(loaded.public_key(), key.public_key());
    }

    #[test]
    fn create_never_overwrites() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("host.key");
        let first = create(&path).unwrap();
        let err = create(&path).unwrap_err();
        assert!(matches!(
            err,
            KeyFileError::File(PrivateFileError::Exists(_))
        ));
        assert_eq!(load(&path).unwrap().public_key(), first.public_key());
    }

    #[test]
    fn load_refuses_group_or_world_access() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("host.key");
        create(&path).unwrap();
        for mode in [0o640, 0o604, 0o660, 0o644] {
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(mode)).unwrap();
            let err = load(&path).unwrap_err();
            assert!(
                matches!(err, KeyFileError::File(PrivateFileError::TooOpen { .. })),
                "mode {mode:o}"
            );
        }
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o400)).unwrap();
        assert!(load(&path).is_ok());
    }

    #[test]
    fn load_refuses_a_symbolic_link_to_the_key() {
        let dir = tempfile::tempdir().unwrap();
        let real = dir.path().join("elsewhere.key");
        create(&real).unwrap();
        let link = dir.path().join("host.key");
        std::os::unix::fs::symlink(&real, &link).unwrap();
        assert!(matches!(
            load(&link),
            Err(KeyFileError::File(PrivateFileError::Link(_)))
        ));
        assert!(load(&real).is_ok());
    }

    #[test]
    fn load_refuses_wrong_length_and_missing_files() {
        let dir = tempfile::tempdir().unwrap();
        let short = dir.path().join("short.key");
        private_file::create(&short, &[7u8; 63]).unwrap();
        assert!(matches!(load(&short), Err(KeyFileError::Length(_))));
        let long = dir.path().join("long.key");
        private_file::create(&long, &[7u8; 65]).unwrap();
        assert!(matches!(
            load(&long),
            Err(KeyFileError::File(PrivateFileError::Size { .. }))
        ));
        assert!(load(&dir.path().join("absent.key")).is_err());
    }
}
