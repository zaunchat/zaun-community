//! `address`, `id` and `status`: read-only, safe while the daemon runs (they never open the
//! SimpleX store), and never print secrets.

use std::path::Path;

use zaun_community_engine::CreationPolicy;
use zaun_community_protocol::b64;
use zaun_community_protocol::crypto::host_id;

use crate::config::FileConfig;
use crate::error::HostError;
use crate::keyfile;
use crate::lock::StoreLock;
use crate::passphrase::{PASSPHRASE_ENV, Passphrase};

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

/// Prints the host id and public key (base64url), for owners creating a delegation.
pub(super) fn id(config: &FileConfig) -> Result<(), HostError> {
    let key = keyfile::load(&config.layout().host_key())?;
    let public = key.public_key();
    drop(key);
    say!("host_id: {}", host_id(&public).to_b64());
    say!("public_key: {}", b64::encode(public.as_bytes()));
    Ok(())
}

/// The host part of a server address, without its fingerprint.
fn server_host(address: &str) -> &str {
    address.rsplit_once('@').map_or("?", |(_, host)| host)
}

fn check(ok: &mut bool, label: &str, result: Result<String, String>) {
    match result {
        Ok(detail) => say!("  ok    {label}: {detail}"),
        Err(why) => {
            *ok = false;
            say!("  FAIL  {label}: {why}");
        }
    }
}

/// Checks the configuration, files and permissions; fails when any check fails.
pub(super) fn status(config_path: &Path) -> Result<(), HostError> {
    say!("config: {}", config_path.display());
    let config = FileConfig::load(config_path)?;
    let layout = config.layout();
    let mut ok = true;
    say!("data_dir: {}", config.data_dir.display());
    let running = StoreLock::is_held(&layout.simplex_dir());
    say!("running: {}", if running { "yes" } else { "no" });
    let key = keyfile::load(&layout.host_key())
        .map(|k| format!("host id {}", host_id(&k.public_key()).to_b64()))
        .map_err(|e| e.to_string());
    check(&mut ok, "host.key", key);
    let passphrase = if std::env::var_os(PASSPHRASE_ENV).is_some() {
        Ok(format!("from ${PASSPHRASE_ENV}"))
    } else {
        Passphrase::read_file(&config.passphrase_file)
            .map(|_| format!("{} (mode ok)", config.passphrase_file.display()))
            .map_err(|e| e.to_string())
    };
    check(&mut ok, "store passphrase", passphrase);
    let db = std::fs::metadata(layout.host_db())
        .map(|m| format!("{} bytes", m.len()))
        .map_err(|e| e.to_string());
    check(&mut ok, "host.db", db);
    let has_address = layout.address_file().exists();
    say!(
        "address: {}",
        if has_address {
            "made"
        } else {
            "not yet (run once)"
        }
    );
    let smp: Vec<&str> = config.smp_servers.iter().map(|s| server_host(s)).collect();
    say!(
        "smp_servers: {}",
        if smp.is_empty() {
            "the official SimpleX servers (default)".to_owned()
        } else {
            smp.join(", ")
        }
    );
    let xftp: Vec<&str> = config.xftp_servers.iter().map(|s| server_host(s)).collect();
    say!(
        "xftp_servers: {}",
        if xftp.is_empty() && smp.is_empty() {
            "the official SimpleX XFTP servers (default)".to_owned()
        } else if xftp.is_empty() {
            "none (attachments off: named smp_servers need named xftp_servers)".to_owned()
        } else {
            xftp.join(", ")
        }
    );
    say!("max_connections: {}", config.max_connections);
    say!("in_flight_window: {}", config.in_flight_window);
    let creation = match &config.creation {
        CreationPolicy::Closed => "closed".to_owned(),
        CreationPolicy::Open => "open".to_owned(),
        CreationPolicy::AllowList(ids) => format!("allow_list ({} ids)", ids.len()),
    };
    say!("community_creation: {creation}");
    say!("log_level: {}", config.log_level.name());
    if ok {
        Ok(())
    } else {
        Err(HostError::Invalid("status: some checks failed"))
    }
}
