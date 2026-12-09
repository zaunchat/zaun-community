//! Server address checks, and writing a fresh configuration file for `zaun-host init`.

use std::path::Path;

use simplex_client::smp::SmpServer;
use simplex_client::xftp::XftpServer;

use super::ConfigError;

/// Which server list an address belongs to.
#[derive(Debug, Clone, Copy)]
pub(super) enum Kind {
    Smp,
    Xftp,
}

/// Every address parses as `simplex-client` will parse it and carries no password.
pub(super) fn check(field: &'static str, list: &[String], kind: Kind) -> Result<(), ConfigError> {
    for (index, address) in list.iter().enumerate() {
        let bad = |why| ConfigError::BadServer { field, index, why };
        let password = match kind {
            Kind::Smp => {
                if !address.trim().starts_with("smp://") {
                    return Err(bad("expected smp://"));
                }
                let s: SmpServer = address.parse().map_err(|_| bad("does not parse"))?;
                s.basic_auth.is_some()
            }
            Kind::Xftp => {
                if !address.trim().starts_with("xftp://") {
                    return Err(bad("expected xftp://"));
                }
                let s: XftpServer = address.parse().map_err(|_| bad("does not parse"))?;
                s.basic_auth.is_some()
            }
        };
        if password {
            return Err(ConfigError::ServerPassword { field, index });
        }
    }
    Ok(())
}

fn quoted(s: &str) -> String {
    toml::Value::String(s.to_owned()).to_string()
}

fn list(items: &[String]) -> String {
    if items.is_empty() {
        return "[]".to_owned();
    }
    let lines: Vec<String> = items
        .iter()
        .map(|s| format!("  {},\n", quoted(s)))
        .collect();
    format!("[\n{}]", lines.concat())
}

/// A configuration file for `data_dir` and the chosen servers, with every other key at its
/// default and documented. It holds no secret.
#[must_use]
pub fn render(data_dir: &Path, smp: &[String], xftp: &[String]) -> String {
    format!(
        "# zaun-host configuration. Holds no keys, passphrases or credentials:\n\
         # host.key and simplex.key live in data_dir (mode 0600), or set ZAUN_HOST_PASSPHRASE.\n\
         data_dir = {dir}\n\n\
         # SMP relays for the host's queues. Empty: the official SimpleX servers.\n\
         smp_servers = {smp}\n\n\
         # XFTP servers for files. Empty: the official SimpleX ones when smp_servers is empty\n\
         # too; with your own smp_servers, list your own here or attachments are off.\n\
         xftp_servers = {xftp}\n\n\
         # Most connections (connected or connecting) before new requests are rejected.\n\
         max_connections = {max}\n\n\
         # Per-member in-flight window, 32..=64 transport messages.\n\
         in_flight_window = {window}\n\n\
         # Who may create communities: \"closed\", \"allow_list\" or \"open\".\n\
         community_creation = \"closed\"\n\
         # With allow_list: the community ids (base64url) whose owners may create.\n\
         creation_allow_list = []\n\n\
         # off | error | warn | info | debug. Never logs content, keys or links.\n\
         log_level = \"info\"\n\n\
         # New zaun-host releases, signed by the project's release key. notify: log them\n\
         # (one small request to GitHub every check_hours); auto: also install them in the\n\
         # window (UTC) and roll back by itself if the new version does not start; off: never ask.\n\
         [update]\n\
         mode = \"notify\"\n\
         channel = \"stable\"\n\
         check_hours = 12\n\
         window = \"03:00-05:00\"\n",
        dir = quoted(&data_dir.to_string_lossy()),
        smp = list(smp),
        xftp = list(xftp),
        max = super::DEFAULT_MAX_CONNECTIONS,
        window = zaun_community_protocol::limits::IN_FLIGHT_DEFAULT,
    )
}
