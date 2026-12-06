//! The `simplex-client` store passphrase: from `--passphrase-file`, `ZAUN_HOST_PASSPHRASE`, a
//! systemd credential, or a passphrase file (mode 0600), in that order ([`PassphraseSource`]).
//! Never from the configuration file.

use std::fmt;
use std::path::Path;

use zeroize::Zeroizing;

use crate::private_file::{self, PrivateFileError};

mod source;

pub use source::{CREDENTIAL_NAME, CREDENTIALS_DIR_ENV, PassphraseSource};

/// The environment variable that overrides the passphrase file.
pub const PASSPHRASE_ENV: &str = "ZAUN_HOST_PASSPHRASE";

/// Longest passphrase file accepted, in bytes.
const MAX_FILE_LEN: usize = 1024;

/// The store passphrase. `Debug` is redacted; the text is zeroized on drop.
#[derive(Clone)]
pub struct Passphrase(Zeroizing<String>);

impl fmt::Debug for Passphrase {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Passphrase(<redacted>)")
    }
}

/// The passphrase could not be obtained.
#[derive(Debug, thiserror::Error)]
pub enum PassphraseError {
    /// The passphrase file failed its checks.
    #[error(transparent)]
    File(#[from] PrivateFileError),
    /// The passphrase is empty, or not UTF-8.
    #[error("the store passphrase is empty or not valid UTF-8")]
    Invalid,
    /// The operating system's random source failed.
    #[error("the random number generator failed")]
    Rng,
}

impl Passphrase {
    /// Wraps a passphrase the caller already holds (the embedded host's own secret store).
    ///
    /// # Errors
    /// [`PassphraseError::Invalid`] when it is empty.
    pub fn new(text: Zeroizing<String>) -> Result<Self, PassphraseError> {
        if text.trim().is_empty() {
            return Err(PassphraseError::Invalid);
        }
        Ok(Self(text))
    }

    /// The passphrase text, to hand to `simplex_client::ClientBuilder::key`.
    #[must_use]
    pub fn expose(&self) -> &str {
        &self.0
    }

    /// 32 random bytes as 64 hex characters.
    ///
    /// # Errors
    /// [`PassphraseError::Rng`] when the random source fails.
    pub fn generate() -> Result<Self, PassphraseError> {
        let mut raw = Zeroizing::new([0u8; 32]);
        zaun_community_protocol::ids::fill_random(raw.as_mut_slice())
            .map_err(|_| PassphraseError::Rng)?;
        let mut text = Zeroizing::new(String::with_capacity(64));
        for b in raw.iter() {
            for nibble in [b >> 4, b & 0x0f] {
                text.push(char::from(b"0123456789abcdef"[usize::from(nibble)]));
            }
        }
        Ok(Self(text))
    }

    /// Writes a new passphrase file at `path` (mode 0600, never overwriting).
    ///
    /// # Errors
    /// [`PassphraseError::File`] when it exists or cannot be written.
    pub fn write_new(&self, path: &Path) -> Result<(), PassphraseError> {
        let mut bytes = Zeroizing::new(self.0.as_bytes().to_vec());
        bytes.push(b'\n');
        private_file::create(path, &bytes)?;
        Ok(())
    }

    /// Reads a passphrase file (mode 0600); one trailing newline is ignored.
    ///
    /// # Errors
    /// [`PassphraseError`] when the file is too open, missing, empty or not UTF-8.
    pub fn read_file(path: &Path) -> Result<Self, PassphraseError> {
        let bytes = private_file::read(path, MAX_FILE_LEN)?;
        let text = std::str::from_utf8(&bytes).map_err(|_| PassphraseError::Invalid)?;
        let text = text.strip_suffix('\n').unwrap_or(text);
        let text = text.strip_suffix('\r').unwrap_or(text);
        Self::new(Zeroizing::new(text.to_owned()))
    }

    /// `ZAUN_HOST_PASSPHRASE` when set, else the file at `path`.
    ///
    /// # Errors
    /// [`PassphraseError`] as for [`Passphrase::read_file`], or an empty variable.
    pub fn from_env_or_file(path: &Path) -> Result<Self, PassphraseError> {
        match std::env::var_os(PASSPHRASE_ENV) {
            Some(value) => {
                let text = value.into_string().map_err(|_| PassphraseError::Invalid)?;
                Self::new(Zeroizing::new(text))
            }
            None => Self::read_file(path),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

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
}
