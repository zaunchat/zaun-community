//! Where the store passphrase comes from, first match wins: `--passphrase-file PATH`,
//! `ZAUN_HOST_PASSPHRASE`, a systemd credential (`$CREDENTIALS_DIRECTORY/zaun-host-passphrase`,
//! `LoadCredential=` or `LoadCredentialEncrypted=`), then `passphrase_file` in the
//! configuration (default `<data_dir>/simplex.key`). `run`, `status`, `doctor` and `init` use
//! this one order.

use std::path::{Path, PathBuf};

use zeroize::Zeroizing;

use super::{PASSPHRASE_ENV, Passphrase, PassphraseError};
use crate::config::FileConfig;

/// The variable systemd sets to the service's credentials directory.
pub const CREDENTIALS_DIR_ENV: &str = "CREDENTIALS_DIRECTORY";
/// The credential holding the store passphrase in that directory.
pub const CREDENTIAL_NAME: &str = "zaun-host-passphrase";

/// One source of the store passphrase.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PassphraseSource {
    /// `--passphrase-file PATH` on the command line.
    Flag(PathBuf),
    /// `ZAUN_HOST_PASSPHRASE`.
    Env,
    /// `$CREDENTIALS_DIRECTORY/zaun-host-passphrase`.
    Credential(PathBuf),
    /// The configured passphrase file.
    File(PathBuf),
}

impl PassphraseSource {
    /// The source in force, from what is set: `credential` is the credential file when the
    /// credentials directory is set and holds one.
    #[must_use]
    pub fn pick(
        flag: Option<&Path>,
        env_set: bool,
        credential: Option<PathBuf>,
        configured: &Path,
    ) -> Self {
        match (flag, env_set, credential) {
            (Some(f), _, _) => Self::Flag(f.to_owned()),
            (None, true, _) => Self::Env,
            (None, false, Some(c)) => Self::Credential(c),
            (None, false, None) => Self::File(configured.to_owned()),
        }
    }

    /// [`PassphraseSource::pick`] from this process's environment.
    #[must_use]
    pub fn current(flag: Option<&Path>, configured: &Path) -> Self {
        let credential = std::env::var_os(CREDENTIALS_DIR_ENV)
            .map(|d| PathBuf::from(d).join(CREDENTIAL_NAME))
            .filter(|p| p.is_file());
        let env_set = std::env::var_os(PASSPHRASE_ENV).is_some();
        Self::pick(flag, env_set, credential, configured)
    }

    /// Whether the passphrase lives outside the data directory's own `passphrase_file`, so
    /// `init` writes none.
    #[must_use]
    pub const fn external(&self) -> bool {
        !matches!(self, Self::File(_))
    }

    /// Where it comes from, for output: a path or a variable name, never the value.
    #[must_use]
    pub fn describe(&self) -> String {
        match self {
            Self::Flag(p) => format!("{} (--passphrase-file)", p.display()),
            Self::Env => format!("${PASSPHRASE_ENV}"),
            Self::Credential(p) => format!("{} (systemd credential)", p.display()),
            Self::File(p) => p.display().to_string(),
        }
    }

    /// Reads the passphrase from this source.
    ///
    /// # Errors
    /// [`PassphraseError`] for an empty variable, or a file that is missing, too open,
    /// empty or not UTF-8.
    pub fn read(&self) -> Result<Passphrase, PassphraseError> {
        match self {
            Self::Env => {
                let value = std::env::var_os(PASSPHRASE_ENV).unwrap_or_default();
                let text = value.into_string().map_err(|_| PassphraseError::Invalid)?;
                Passphrase::new(Zeroizing::new(text))
            }
            Self::Flag(p) | Self::Credential(p) | Self::File(p) => Passphrase::read_file(p),
        }
    }
}

impl Passphrase {
    /// The store passphrase of `config`, from the first source that is set, with the source.
    ///
    /// # Errors
    /// As [`PassphraseSource::read`].
    pub fn resolve(config: &FileConfig) -> Result<(Self, PassphraseSource), PassphraseError> {
        let source =
            PassphraseSource::current(config.passphrase_flag.as_deref(), &config.passphrase_file);
        Ok((source.read()?, source))
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn the_flag_wins_then_the_variable_then_a_credential_then_the_configured_file() {
        let flag = Path::new("/run/flag.key");
        let cred = PathBuf::from("/run/credentials/zaun-host.service/zaun-host-passphrase");
        let file = Path::new("/srv/data/simplex.key");
        let pick = PassphraseSource::pick;
        assert_eq!(
            pick(Some(flag), true, Some(cred.clone()), file),
            PassphraseSource::Flag(flag.to_owned())
        );
        assert_eq!(
            pick(None, true, Some(cred.clone()), file),
            PassphraseSource::Env
        );
        assert_eq!(
            pick(None, false, Some(cred.clone()), file),
            PassphraseSource::Credential(cred)
        );
        assert_eq!(
            pick(None, false, None, file),
            PassphraseSource::File(file.to_owned())
        );
        assert!(!pick(None, false, None, file).external());
        assert!(pick(None, true, None, file).external());
    }

    #[test]
    fn a_credential_file_of_mode_0400_is_read() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(CREDENTIAL_NAME);
        std::fs::write(&path, b"correct horse battery staple\n").unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o400)).unwrap();
        let read = PassphraseSource::Credential(path).read().unwrap();
        assert_eq!(read.expose(), "correct horse battery staple");
    }
}
