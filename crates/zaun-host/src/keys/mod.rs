//! The host's secrets on disk: the signing key file, the host secret file, the store
//! passphrase, and the mode-0600 file rules they follow.

pub mod keyfile;
pub mod passphrase;
pub mod private_file;
pub mod secret_file;
pub(crate) mod secrets;
