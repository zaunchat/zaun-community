//! `zaun-host bot <install|list|info|update|grant|enable|disable|remove|logs|search|registry> …`.

use std::path::PathBuf;

use super::args::{ArgError, Command, ConfigSource, RegistryOp};
use crate::config::valid_host;
use crate::control::{BotRequest, Find, PackageArg};

fn err<T>(msg: impl Into<String>) -> Result<T, ArgError> {
    Err(ArgError(msg.into()))
}

/// Capabilities `--grant` and `--capabilities` may name.
const CAPABILITIES: &[&str] = &[
    "message_content",
    "members",
    "presence",
    "timers",
    "attachments",
    "voice",
    "dms",
];

/// A permission name (`SEND_MESSAGES`), a capability name, `storage:<MiB>`,
/// `network:<host>` or `local_network:<host:port>`.
fn capability(cap: &str) -> Result<String, ArgError> {
    let ok = CAPABILITIES.contains(&cap)
        || zaun_community_protocol::bits::Permissions::from_name(cap).is_some()
        || cap
            .strip_prefix("storage:")
            .is_some_and(|n| n.parse::<u32>().is_ok())
        || cap.strip_prefix("network:").is_some_and(valid_host)
        || cap
            .strip_prefix("local_network:")
            .is_some_and(zaun_community_protocol::command::object::local_address_ok);
    if ok {
        Ok(cap.to_owned())
    } else {
        err(format!("unknown capability {cap:?}"))
    }
}

fn list(value: &str) -> Result<Vec<String>, ArgError> {
    value
        .split(',')
        .filter(|s| !s.is_empty())
        .map(capability)
        .collect()
}

/// A base64url bot (22 characters) or community (43) id, which may start with `-`: one in
/// 64 does, and no option is that long without a second `-`.
fn looks_like_id(arg: &str) -> bool {
    matches!(arg.len(), 22 | 43)
        && !arg.starts_with("--")
        && arg
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

/// A package file made absolute, since the host resolves it from its own directory; URLs
/// and app ids stay as they are.
fn source_path(source: String) -> String {
    if !matches!(PackageArg::parse(&source), PackageArg::File(_)) {
        return source;
    }
    std::path::absolute(&source).map_or(source, |p| p.to_string_lossy().into_owned())
}

/// A `SHA3-256` in hex.
fn sha3(value: String) -> Result<String, ArgError> {
    if value.len() == 64 && value.bytes().all(|b| b.is_ascii_hexdigit()) {
        Ok(value.to_ascii_lowercase())
    } else {
        err("--sha3 takes the package's SHA3-256 as 64 hex digits")
    }
}

#[derive(Default)]
struct BotOpts {
    config: Option<PathBuf>,
    data_dir: Option<PathBuf>,
    community: Option<String>,
    grant: Option<Vec<String>>,
    grant_all: bool,
    yes: bool,
    permissions: Option<String>,
    capabilities: Vec<String>,
    all: bool,
    follow: bool,
    set: Vec<String>,
    unset: Vec<String>,
    registry: Option<String>,
    prerelease: bool,
    sha3: Option<String>,
    check: bool,
    value_files: Vec<(String, PathBuf)>,
    positional: Vec<String>,
}

/// Parses the arguments after `bot`.
pub(super) fn parse(rest: &[String]) -> Result<Command, ArgError> {
    let Some((sub, rest)) = rest.split_first() else {
        return err(
            "bot needs a subcommand: install, list, info, update, grant, config, enable, disable, remove, logs, search, registry",
        );
    };
    let mut o = BotOpts::default();
    let mut it = rest.iter();
    while let Some(flag) = it.next() {
        if flag == "--" {
            // Everything after `--` is positional, even when it starts with `-`.
            o.positional.extend(it.by_ref().cloned());
            break;
        }
        let mut value = || match it.next() {
            Some(v) if !v.starts_with("--") => Ok(v.clone()),
            _ => err(format!("{flag} needs a value")),
        };
        match flag.as_str() {
            "--config" | "-c" => o.config = Some(value()?.into()),
            "--data-dir" | "-d" => o.data_dir = Some(value()?.into()),
            "--community" => o.community = Some(value()?),
            "--bot" => o.positional.push(value()?),
            "--grant" => o.grant = Some(list(&value()?)?),
            "--grant-all" => o.grant_all = true,
            "--yes" | "-y" => o.yes = true,
            "--permissions" => {
                let v = value()?;
                if v.parse::<u64>().is_err() {
                    return err("--permissions takes the decimal permission bits");
                }
                o.permissions = Some(v);
            }
            "--capabilities" => o.capabilities = list(&value()?)?,
            "--all" => o.all = true,
            "--set" => {
                let v = value()?;
                if !v.contains('=') {
                    return err("--set takes KEY=VALUE");
                }
                o.set.push(v);
            }
            "--value-file" => {
                // `-` is read from stdin, so `--value-file token=-` needs no special case.
                let v = match it.next() {
                    Some(v) => v.clone(),
                    None => return err("--value-file needs KEY=FILE"),
                };
                let Some((key, file)) = v
                    .split_once('=')
                    .filter(|(k, f)| !k.is_empty() && !f.is_empty())
                else {
                    return err("--value-file takes KEY=FILE (FILE - reads stdin)");
                };
                o.value_files.push((key.to_owned(), PathBuf::from(file)));
            }
            "--unset" => o.unset.push(value()?),
            "--list" => {}
            "--registry" => o.registry = Some(value()?),
            "--prerelease" => o.prerelease = true,
            "--sha3" => o.sha3 = Some(sha3(value()?)?),
            "--check" => o.check = true,
            "--follow" | "-f" => o.follow = true,
            "-h" | "--help" => return Ok(Command::Help),
            other if !other.starts_with('-') || looks_like_id(other) => {
                o.positional.push(other.to_owned());
            }
            other => return err(format!("unknown option {other:?} for bot {sub}")),
        }
    }
    o.build(sub)
}

impl BotOpts {
    fn community(&mut self, sub: &str) -> Result<String, ArgError> {
        self.community
            .take()
            .ok_or_else(|| ArgError(format!("bot {sub} needs --community ID")))
    }

    fn one(&mut self, sub: &str, what: &str) -> Result<String, ArgError> {
        match self.positional.len() {
            1 => Ok(self.positional.remove(0)),
            _ => err(format!("bot {sub} takes one {what}")),
        }
    }

    fn config_source(&mut self) -> Result<ConfigSource, ArgError> {
        match (self.config.take(), self.data_dir.take()) {
            (Some(_), Some(_)) => err("give --config or --data-dir, not both"),
            (Some(f), None) => Ok(ConfigSource::File(f)),
            (None, Some(d)) => Ok(ConfigSource::DataDir(d)),
            (None, None) => Ok(ConfigSource::Default),
        }
    }

    /// `bot registry list` and `bot registry reset NAME`.
    fn registry_command(mut self) -> Result<Command, ArgError> {
        let mut pos = std::mem::take(&mut self.positional).into_iter();
        let op = match (pos.next().as_deref(), pos.next(), pos.next()) {
            (Some("list"), None, None) => RegistryOp::List,
            (Some("reset"), Some(name), None) => RegistryOp::Reset(name),
            _ => return err("bot registry takes list, or reset NAME"),
        };
        Ok(Command::Registry {
            source: self.config_source()?,
            op,
            yes: self.yes,
        })
    }

    fn build(mut self, sub: &str) -> Result<Command, ArgError> {
        if sub == "registry" {
            return self.registry_command();
        }
        let bot = |o: &mut Self| -> Result<(String, String), ArgError> {
            Ok((o.community(sub)?, o.one(sub, "BOT")?))
        };
        let request = match sub {
            "install" => {
                if self.grant_all && self.grant.is_some() {
                    return err("give --grant or --grant-all, not both");
                }
                let community = self.community(sub)?;
                let source = source_path(self.one(sub, "APP_ID[@VERSION], FILE or https:// URL")?);
                let app = matches!(PackageArg::parse(&source), PackageArg::App { .. });
                if app && self.sha3.is_some() {
                    return err("--sha3 is for a FILE or URL; a registry release has its own");
                }
                if !app && (self.registry.is_some() || self.prerelease) {
                    return err("--registry and --prerelease are for APP_ID[@VERSION]");
                }
                // `None` grants everything the manifest asks for (within `[bots]`): with
                // --grant-all, or after the operator read the request and said yes. --yes
                // skips that reading, so on its own it grants nothing; `bot grant` adds more.
                let grant = match (self.grant.take(), self.grant_all, self.yes) {
                    (Some(names), _, _) => Some(names),
                    (None, true, _) | (None, false, false) => None,
                    (None, false, true) => Some(Vec::new()),
                };
                BotRequest::Install {
                    community,
                    source,
                    grant,
                    find: Find {
                        registry: self.registry.take(),
                        prerelease: self.prerelease,
                        sha3: self.sha3.take(),
                        yank_confirmed: false,
                    },
                }
            }
            "search" => {
                let query = std::mem::take(&mut self.positional).join(" ");
                BotRequest::Search {
                    registry: self.registry.take(),
                    query,
                }
            }
            "list" => BotRequest::List {
                community: self.community.take(),
            },
            "info" => {
                let (community, bot) = bot(&mut self)?;
                BotRequest::Info { community, bot }
            }
            "update" => {
                let community = self.community(sub)?;
                let mut pos = std::mem::take(&mut self.positional).into_iter();
                let (bot, source) = (pos.next(), pos.next());
                if pos.next().is_some() || self.all == bot.is_some() {
                    return err("bot update takes BOT [FILE|URL], or --all");
                }
                if self.check && source.is_some() {
                    return err("bot update --check takes no package");
                }
                if self.sha3.is_some() && source.is_none() {
                    return err("--sha3 is for a FILE or URL");
                }
                BotRequest::Update {
                    community,
                    bot,
                    source: source.map(source_path),
                    check: self.check,
                    sha3: self.sha3.take(),
                }
            }
            "grant" => {
                let (community, bot) = bot(&mut self)?;
                if self.permissions.is_none() && self.capabilities.is_empty() {
                    return err("bot grant needs --permissions and/or --capabilities");
                }
                let (permissions, capabilities) = (
                    self.permissions.take(),
                    std::mem::take(&mut self.capabilities),
                );
                BotRequest::Grant {
                    community,
                    bot,
                    permissions,
                    capabilities,
                }
            }
            "config" => {
                let (community, bot) = bot(&mut self)?;
                if self
                    .value_files
                    .iter()
                    .filter(|(_, f)| f.as_os_str() == "-")
                    .count()
                    > 1
                {
                    return err("only one --value-file can read stdin");
                }
                BotRequest::Config {
                    community,
                    bot,
                    set: std::mem::take(&mut self.set),
                    unset: std::mem::take(&mut self.unset),
                }
            }
            "enable" | "disable" | "remove" | "logs" => {
                let (community, bot) = bot(&mut self)?;
                match sub {
                    "enable" => BotRequest::Enable { community, bot },
                    "disable" => BotRequest::Disable { community, bot },
                    "remove" => BotRequest::Remove { community, bot },
                    _ => BotRequest::Logs {
                        community,
                        bot,
                        after: None,
                    },
                }
            }
            other => return err(format!("unknown bot subcommand {other:?}")),
        };
        if !self.positional.is_empty() {
            return err(format!("bot {sub}: unexpected {:?}", self.positional[0]));
        }
        let source = self.config_source()?;
        if !self.value_files.is_empty() && !matches!(request, BotRequest::Config { .. }) {
            return err("--value-file is for bot config");
        }
        Ok(Command::Bot {
            source,
            request,
            yes: self.yes,
            follow: self.follow,
            value_files: self.value_files,
        })
    }
}
