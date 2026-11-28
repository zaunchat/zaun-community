//! The configured relays, checked offline: nothing here resolves a name or opens a socket.
//!
//! `FileConfig` has already refused an empty `smp_servers`, unparsable addresses and server
//! passwords; this adds what validation cannot refuse: relays of the SimpleX preset
//! operators, whose conditions restrict third-party applications (`hosting.md`, "Choosing SMP
//! and XFTP servers"), and loopback relays members cannot reach.

use std::net::IpAddr;

use simplex_client::smp::SmpServer;
use simplex_client::xftp::{self, XftpServer};

use super::Report;
use crate::config::FileConfig;

/// The domains of the operators behind `simplex-client`'s preset servers (SimpleX Chat on
/// `simplex.im`, Flux on `simplexonflux.com`; `hosting.md`). `simplex-client` keeps its SMP
/// preset list private, so SMP servers are matched on these domains; XFTP servers are also
/// matched against `simplex_client::xftp::preset_servers`.
const PRESET_DOMAINS: [&str; 2] = ["simplex.im", "simplexonflux.com"];

/// Whether `host` is one of [`PRESET_DOMAINS`] or under one.
pub(super) fn preset_host(host: &str) -> bool {
    let host = host.trim_end_matches('.').to_ascii_lowercase();
    PRESET_DOMAINS.iter().any(|domain| {
        host == *domain
            || host
                .strip_suffix(domain)
                .is_some_and(|rest| rest.ends_with('.'))
    })
}

/// Whether `host` names this machine.
pub(super) fn loopback_host(host: &str) -> bool {
    let host = host.trim_start_matches('[').trim_end_matches(']');
    host.eq_ignore_ascii_case("localhost")
        || host.parse::<IpAddr>().is_ok_and(|ip| ip.is_loopback())
}

/// What the report needs of one server: its hosts (no fingerprint) and port.
struct Server {
    hosts: Vec<String>,
    port: Option<u16>,
    preset_key: bool,
}

impl Server {
    fn shown(&self) -> String {
        let host = self.hosts.first().map_or("?", String::as_str);
        match self.port {
            Some(port) => format!("{host}:{port}"),
            None => host.to_owned(),
        }
    }

    fn preset(&self) -> bool {
        self.preset_key || self.hosts.iter().any(|h| preset_host(h))
    }

    fn loopback(&self) -> bool {
        !self.hosts.is_empty() && self.hosts.iter().all(|h| loopback_host(h))
    }
}

fn smp(address: &str) -> Option<Server> {
    let s: SmpServer = address.parse().ok()?;
    Some(Server {
        hosts: s.hosts,
        port: s.port,
        preset_key: false,
    })
}

fn xftp(address: &str, presets: &[XftpServer]) -> Option<Server> {
    let s: XftpServer = address.parse().ok()?;
    Some(Server {
        preset_key: presets.iter().any(|p| p.key_hash == s.key_hash),
        hosts: s.hosts,
        port: s.port,
    })
}

const PRESET_WHY: &str = "run by a SimpleX preset operator, whose conditions (simplex-chat \
     PRIVACY.md:226-236) limit third-party apps to user-to-user messaging or bots sending \
     messages users request; whether a community host fits is your judgement and \
     responsibility (hosting.md), or choose other servers or run your own";

fn list(report: &mut Report, field: &str, servers: &[Option<Server>], none: &str) {
    if servers.is_empty() {
        report.ok(field, none);
        return;
    }
    let shown: Vec<String> = servers
        .iter()
        .map(|s| s.as_ref().map_or_else(|| "?".to_owned(), Server::shown))
        .collect();
    report.ok(
        field,
        format!("{} configured: {}", servers.len(), shown.join(", ")),
    );
    for (i, server) in servers.iter().enumerate() {
        let Some(server) = server else { continue };
        let label = format!("{field}[{i}]");
        if server.preset() {
            report.warn(label, format!("{} is {PRESET_WHY}", server.shown()));
        } else if server.loopback() {
            report.warn(
                label,
                format!(
                    "{} is on loopback: only this machine reaches it, members elsewhere cannot",
                    server.shown()
                ),
            );
        }
    }
}

/// Reports the server lists, and a warning for each preset-operator or loopback relay.
pub(super) fn check(config: &FileConfig, report: &mut Report) {
    let smp_servers: Vec<_> = config.smp_servers.iter().map(|a| smp(a)).collect();
    // Validation refuses an empty list, so this branch is never taken from a loaded file.
    list(report, "smp_servers", &smp_servers, "none");
    let presets = xftp::preset_servers();
    let xftp_servers: Vec<_> = config
        .xftp_servers
        .iter()
        .map(|a| xftp(a, &presets))
        .collect();
    list(
        report,
        "xftp_servers",
        &xftp_servers,
        "none (no file transfer, and never the XFTP presets)",
    );
}
