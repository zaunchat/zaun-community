//! The `simplex-client` store passphrase: from `--passphrase-file`, `ZAUN_HOST_PASSPHRASE`, a
//! systemd credential, or a passphrase file (mode 0600), in that order ([`PassphraseSource`]).
//! Never from the configuration file.

mod source;
#[cfg(test)]
mod tests;
mod value;

pub use source::{CREDENTIAL_NAME, CREDENTIALS_DIR_ENV, PassphraseSource};
pub use value::{PASSPHRASE_ENV, Passphrase, PassphraseError};
