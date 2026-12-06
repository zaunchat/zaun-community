//! `zaun-host address`: prints the SimpleX address the last `run` wrote. Read-only and
//! safe while the daemon runs.

use crate::cli::say::say;
use crate::config::FileConfig;
use crate::error::HostError;

/// Prints the address the last `run` wrote.
pub(super) fn address(config: &FileConfig) -> Result<(), HostError> {
    let path = config.layout().address_file();
    match std::fs::read_to_string(&path) {
        Ok(text) => {
            say!("{}", text.trim());
            Ok(())
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Err(HostError::Invalid(
            "no address yet: start the host once with `zaun-host run`",
        )),
        Err(source) => Err(HostError::Io { path, source }),
    }
}
