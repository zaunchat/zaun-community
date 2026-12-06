//! The host secret file `secret.key`: 32 random bytes, mode 0600, refused when looser,
//! zeroized after loading. Invitation secrets and the sealing key of secrets at rest derive
//! from it, never from the signing key (`hosting.md`, "Data directory layout").

use std::path::Path;

use zaun_community_engine::{HOST_SECRET_LEN, HostSecret};
use zeroize::Zeroizing;

use crate::keys::keyfile::KeyFileError;
use crate::keys::private_file::{self, PrivateFileError};

/// Generates a fresh host secret and writes it to `path` (mode 0600, never overwriting).
///
/// # Errors
/// [`KeyFileError`] when the file exists or cannot be written.
pub fn create(path: &Path) -> Result<HostSecret, KeyFileError> {
    let secret = HostSecret::generate().map_err(|_| KeyFileError::Rng)?;
    private_file::create(path, secret.expose_secret())?;
    Ok(secret)
}

/// Loads the host secret from `path`, refusing a file readable by group or others, a
/// symbolic link, a file another user owns, and any length but 32 bytes.
///
/// # Errors
/// [`KeyFileError`] when the file is missing, too open, a link, not ours or not 32 bytes.
pub fn load(path: &Path) -> Result<HostSecret, KeyFileError> {
    let bytes = private_file::read_owned(path, HOST_SECRET_LEN)?;
    let mut raw = Zeroizing::new([0u8; HOST_SECRET_LEN]);
    if bytes.len() != HOST_SECRET_LEN {
        return Err(KeyFileError::Length(path.display().to_string()));
    }
    raw.copy_from_slice(&bytes);
    Ok(HostSecret::from_bytes(&raw))
}

/// [`load`], or [`create`] when there is no file yet: the first start of a host made before
/// `secret.key` existed (its sealed secrets then move to it once, `host.db` refusing any
/// other secret afterwards).
///
/// # Errors
/// As [`load`] and [`create`].
pub fn load_or_create(path: &Path) -> Result<HostSecret, KeyFileError> {
    match load(path) {
        Err(KeyFileError::File(PrivateFileError::Io { source, .. }))
            if source.kind() == std::io::ErrorKind::NotFound =>
        {
            create(path)
        }
        other => other,
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    #[test]
    fn a_secret_key_is_made_once_with_mode_0600_and_loaded_again() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("secret.key");
        let made = load_or_create(&path).unwrap();
        let mode = std::fs::metadata(&path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600);
        assert_eq!(std::fs::metadata(&path).unwrap().len(), 32);
        let again = load_or_create(&path).unwrap();
        assert_eq!(again.expose_secret(), made.expose_secret());
        assert!(create(&path).is_err(), "never overwrites");
    }

    #[test]
    fn a_loose_or_wrong_sized_secret_key_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("secret.key");
        create(&path).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o644)).unwrap();
        assert!(matches!(
            load_or_create(&path),
            Err(KeyFileError::File(PrivateFileError::TooOpen { .. }))
        ));
        let short = dir.path().join("short.key");
        private_file::create(&short, &[1; 31]).unwrap();
        assert!(matches!(load(&short), Err(KeyFileError::Length(_))));
    }
}
