//! [`parse`]: the arguments after the program name, flag by flag.

use std::path::PathBuf;

use super::bot;
use super::command::{ArgError, Command, err};
use super::options::Options;

/// Parses the arguments after the program name.
///
/// # Errors
/// [`ArgError`] for an unknown command or option, or a missing value.
pub fn parse(args: &[String]) -> Result<Command, ArgError> {
    let Some((command, rest)) = args.split_first() else {
        return Ok(Command::Help);
    };
    if command == "bot" {
        return bot::parse(rest);
    }
    if command == "dev" {
        return dev(rest);
    }
    if command == "update" {
        return update(rest);
    }
    let mut opts = Options::default();
    let mut it = rest.iter();
    while let Some(flag) = it.next() {
        let mut value = || match it.next() {
            Some(v) if !v.starts_with("--") => Ok(v.clone()),
            _ => err(format!("{flag} needs a value")),
        };
        match flag.as_str() {
            "--config" | "-c" => set_once(&mut opts.config, value()?.into(), flag)?,
            "--data-dir" | "-d" => set_once(&mut opts.data_dir, value()?.into(), flag)?,
            "--smp" if command == "init" => opts.smp.push(value()?),
            "--xftp" if command == "init" => opts.xftp.push(value()?),
            "--community" if command == "export" || command == "purge" => {
                set_once(&mut opts.community, value()?.into(), flag)?;
            }
            "--out" if command == "export" => set_once(&mut opts.out, value()?.into(), flag)?,
            "--passphrase-file" if PASSPHRASE_COMMANDS.contains(&command.as_str()) => {
                set_once(&mut opts.passphrase_file, value()?.into(), flag)?;
            }
            "--descriptor" if command == "import" => {
                set_once(&mut opts.descriptor, value()?.into(), flag)?;
            }
            "--dry-run" if command == "import" => opts.dry_run = true,
            "--approval" if command == "import" => {
                set_once(&mut opts.approval, value()?.into(), flag)?;
            }
            "--yes" | "-y" if command == "purge" => opts.yes = true,
            "-h" | "--help" => return Ok(Command::Help),
            other if command == "import" && !other.starts_with('-') => {
                set_once(&mut opts.bundle, other.into(), "the bundle file")?;
            }
            other if (command == "backup" || command == "restore") && !other.starts_with('-') => {
                set_once(&mut opts.dir, other.into(), "the backup directory")?;
            }
            other => return err(format!("unknown option {other:?} for {command}")),
        }
    }
    match command.as_str() {
        "init" => opts.init(),
        "run" | "serve" => opts.store(|source, passphrase_file| Command::Run {
            source,
            passphrase_file,
        }),
        "address" => Ok(Command::Address(opts.source()?)),
        "id" => Ok(Command::Id(opts.source()?)),
        "status" => opts.store(|source, passphrase_file| Command::Status {
            source,
            passphrase_file,
        }),
        "doctor" => opts.store(|source, passphrase_file| Command::Doctor {
            source,
            passphrase_file,
        }),
        "backup" | "restore" => opts.backup(command == "backup"),
        "export" => opts.export(),
        "import" => opts.import(),
        "purge" => opts.purge(),
        "compact" => Ok(Command::Compact(opts.source()?)),
        "help" | "-h" | "--help" => Ok(Command::Help),
        "version" | "-V" | "--version" => Ok(Command::Version),
        other => err(format!("unknown command {other:?}")),
    }
}

/// Commands that take `--passphrase-file`: the bundle passphrase for `export` and `import`,
/// the store passphrase for the others.
const PASSPHRASE_COMMANDS: &[&str] = &["export", "import", "run", "serve", "status", "doctor"];

fn set_once(slot: &mut Option<PathBuf>, value: PathBuf, flag: &str) -> Result<(), ArgError> {
    if slot.replace(value).is_some() {
        return err(format!("{flag} given twice"));
    }
    Ok(())
}

/// `update check | apply [--yes] | rollback [--yes]`, each with `[--channel C]` (check and
/// apply) and `--config F | --data-dir D`.
fn update(args: &[String]) -> Result<Command, ArgError> {
    use super::command::{ArgError, UpdateOp};
    let Some((sub, rest)) = args.split_first() else {
        return err("update needs check, apply or rollback");
    };
    let mut opts = Options::default();
    let (mut channel, mut db) = (None, None);
    let mut it = rest.iter();
    while let Some(flag) = it.next() {
        let mut value = || match it.next() {
            Some(v) if !v.starts_with("--") => Ok(v.clone()),
            _ => err(format!("{flag} needs a value")),
        };
        match flag.as_str() {
            "--config" | "-c" => set_once(&mut opts.config, value()?.into(), flag)?,
            "--data-dir" | "-d" => set_once(&mut opts.data_dir, value()?.into(), flag)?,
            "--channel" if sub == "check" || sub == "apply" => {
                let v = value()?;
                let c = crate::update::Channel::parse(&v)
                    .ok_or_else(|| ArgError("--channel is stable or dev".into()))?;
                if channel.replace(c).is_some() {
                    return err("--channel given twice");
                }
            }
            "--yes" | "-y" if sub == "apply" || sub == "rollback" => opts.yes = true,
            "--db" if sub == "preflight" => set_once(&mut db, value()?.into(), flag)?,
            "-h" | "--help" => return Ok(Command::Help),
            other => return err(format!("unknown option {other:?} for update {sub}")),
        }
    }
    let op = match sub.as_str() {
        "check" => UpdateOp::Check,
        "apply" => UpdateOp::Apply,
        "rollback" => UpdateOp::Rollback,
        "preflight" => {
            UpdateOp::Preflight(db.ok_or_else(|| ArgError("update preflight needs --db".into()))?)
        }
        other => {
            return err(format!(
                "unknown update command {other:?} (check, apply, rollback)"
            ));
        }
    };
    let yes = opts.yes;
    Ok(Command::Update {
        source: opts.source()?,
        op,
        channel,
        yes,
    })
}

/// `dev --bot FILE [--config KEY=VALUE]... [--data D]`.
fn dev(args: &[String]) -> Result<Command, ArgError> {
    let (mut bot, mut data, mut config) = (None, None, Vec::new());
    let mut it = args.iter();
    while let Some(flag) = it.next() {
        let mut value = || match it.next() {
            Some(v) if !v.starts_with("--") => Ok(v.clone()),
            _ => err(format!("{flag} needs a value")),
        };
        match flag.as_str() {
            "--bot" => set_once(&mut bot, value()?.into(), flag)?,
            "--data" => set_once(&mut data, value()?.into(), flag)?,
            "--config" => {
                let v = value()?;
                let Some((k, v)) = v.split_once('=') else {
                    return err(format!("--config {v:?}: expected KEY=VALUE"));
                };
                config.push((k.to_owned(), v.to_owned()));
            }
            "-h" | "--help" => return Ok(Command::Help),
            other => return err(format!("unknown option {other:?} for dev")),
        }
    }
    let Some(bot) = bot else {
        return err("dev needs --bot FILE (a .zbot package or a .wasm component)");
    };
    Ok(Command::Dev(crate::dev::DevOptions { bot, config, data }))
}
