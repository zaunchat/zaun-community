//! The relays a [`HostConfig`] hands `simplex-client`, and the checks before it starts.

use simplex_client::xftp::{XftpServer, preset_servers};

use super::config::HostConfig;
use crate::error::HostError;

impl HostConfig {
    /// The XFTP servers `simplex-client` downloads from, as members are told them: the
    /// named `xftp_servers`, else the official ones when no SMP server is named, else none
    /// (`simplex-client`'s own rule, `engine/files/config.rs` `servers_of`).
    #[must_use]
    pub fn file_server_list(&self) -> Vec<String> {
        let own: Vec<String> = self
            .xftp_servers
            .iter()
            .filter_map(|s| s.parse::<XftpServer>().ok())
            .map(|s| s.without_auth().to_string())
            .collect();
        if !own.is_empty() || !self.file_servers() {
            return own;
        }
        preset_servers().iter().map(ToString::to_string).collect()
    }

    /// Whether the SimpleX client has file servers: the official ones go with the official
    /// SMP servers (no `smp_servers`), and named SMP servers need named XFTP servers.
    #[must_use]
    pub fn file_servers(&self) -> bool {
        simplex_client::types::has_file_servers(&self.relays())
    }

    /// Every relay address for `simplex-client`: SMP first, then XFTP.
    #[must_use]
    pub fn relays(&self) -> Vec<String> {
        self.smp_servers
            .iter()
            .chain(&self.xftp_servers)
            .cloned()
            .collect()
    }

    /// Refuses relays that do not parse or carry a password, and a store in the data directory.
    pub(crate) fn validate(&self) -> Result<(), HostError> {
        crate::config::check_servers(&self.smp_servers, &self.xftp_servers)?;
        if self.max_connections == 0 {
            return Err(HostError::Invalid("max_connections must be at least 1"));
        }
        if self.simplex_dir == self.data_dir {
            return Err(HostError::Invalid(
                "the SimpleX store needs its own directory, not the data directory",
            ));
        }
        Ok(())
    }
}
