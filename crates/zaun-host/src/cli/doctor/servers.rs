//! The configured relays, checked offline: nothing here resolves a name or opens a socket.
//!
//! `FileConfig` has already refused unparsable addresses and server passwords; this names the
//! relays of the SimpleX preset operators (the default when `smp_servers` is empty; their
//! conditions are in `hosting.md`, "Choosing SMP and XFTP servers"), and warns about loopback
//! relays members cannot reach.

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

const PRESET_WHY: &str = "a SimpleX preset server (an official server; its operator's conditions, \
     simplex-chat PRIVACY.md:226-236, are summarised in hosting.md)";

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
            report.ok(label, format!("{} is {PRESET_WHY}", server.shown()));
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

/// Reports the server lists, a note for each preset relay and a warning for each loopback one.
pub(super) fn check(config: &FileConfig, report: &mut Report) {
    let smp_servers: Vec<_> = config.smp_servers.iter().map(|a| smp(a)).collect();
    list(
        report,
        "smp_servers",
        &smp_servers,
        "none named: the official SimpleX servers (simplex-client's presets, the default)",
    );
    let presets = xftp::preset_servers();
    let xftp_servers: Vec<_> = config
        .xftp_servers
        .iter()
        .map(|a| xftp(a, &presets))
        .collect();
    // `simplex-client`'s rule (`has_file_servers`), which `run` follows: the official SMP
    // servers come with the official XFTP servers; named SMP servers need named XFTP ones.
    let none = if config.smp_servers.is_empty() {
        "none named: the official SimpleX XFTP servers, which go with the official SMP servers \
         (attachments on)"
    } else {
        "none: no file transfer (attachments off), since named smp_servers need named \
         xftp_servers"
    };
    list(report, "xftp_servers", &xftp_servers, none);
    bot_voice(config, report);
}

/// Bots join voice through a TURN relay; without one they cannot, unless the operator lets
/// them send directly (showing this host's address).
fn bot_voice(config: &FileConfig, report: &mut Report) {
    let Some(voice) = config.voice.as_ref() else {
        return;
    };
    if !config.bots.enabled || !config.bots.allow_voice {
        return;
    }
    let label = "bots voice";
    if voice.ice_servers.iter().any(|u| crate::config::is_turn(u)) {
        report.ok(label, "bots join voice through the TURN relay");
    } else if config.bots.voice_direct {
        report.warn(
            label,
            "no turn: server in [voice]: bots send media directly, showing this host's IP \
             address to listeners ([bots] voice_direct)",
        );
    } else {
        report.warn(
            label,
            "no turn: server in [voice] ice_servers: bots cannot join voice (add a TURN \
             server, or set [bots] voice_direct = true to show this host's address)",
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn voice_check(text: &str) -> Option<(crate::cli::doctor::Level, String)> {
        let config = FileConfig::parse(&format!("data_dir = \"/d\"\n{text}")).unwrap();
        let mut report = Report::default();
        bot_voice(&config, &mut report);
        report
            .get("bots voice")
            .map(|c| (c.level, c.detail.clone()))
    }

    #[test]
    fn bots_in_voice_without_turn_warn() {
        use crate::cli::doctor::Level;
        assert!(
            voice_check("[voice]\nenabled = false\n").is_none(),
            "voice off"
        );
        let (level, detail) = voice_check("").unwrap();
        assert_eq!(level, Level::Warn);
        assert!(detail.contains("cannot join"), "{detail}");
        let (level, detail) = voice_check("[voice]\n[bots]\nvoice_direct = true\n").unwrap();
        assert_eq!(level, Level::Warn);
        assert!(detail.contains("IP address"), "{detail}");
        let turn = "[voice]\nice_servers = [\"turn:turn.example.org:3478\"]\n\
                    ice_credentials_file = \"/d/turn\"\n";
        assert_eq!(voice_check(turn).map(|c| c.0), Some(Level::Ok));
        assert!(voice_check("[voice]\n[bots]\nallow_voice = false\n").is_none());
    }
}
