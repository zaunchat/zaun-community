//! The arguments after `bot`, flag by flag.

use std::path::PathBuf;

use super::values::{list, looks_like_id, sha3};
use crate::cli::args::command::{ArgError, Command, err};

#[derive(Default)]
pub(super) struct BotOpts {
    pub(super) config: Option<PathBuf>,
    pub(super) data_dir: Option<PathBuf>,
    pub(super) community: Option<String>,
    pub(super) grant: Option<Vec<String>>,
    pub(super) grant_all: bool,
    pub(super) yes: bool,
    pub(super) permissions: Option<String>,
    pub(super) capabilities: Vec<String>,
    pub(super) all: bool,
    pub(super) follow: bool,
    pub(super) set: Vec<String>,
    pub(super) unset: Vec<String>,
    pub(super) registry: Option<String>,
    pub(super) prerelease: bool,
    pub(super) sha3: Option<String>,
    pub(super) check: bool,
    pub(super) value_files: Vec<(String, PathBuf)>,
    pub(super) positional: Vec<String>,
}

/// Parses the arguments after `bot`.
pub(in crate::cli::args) fn parse(rest: &[String]) -> Result<Command, ArgError> {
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
