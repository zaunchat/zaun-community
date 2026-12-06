//! Hand-parsed command line (ADR-0008: no CLI framework).

use std::path::PathBuf;

/// A `bot registry` subcommand.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RegistryOp {
    /// Each registry: name, key id, mark, URL or mirror, stored serial, expiry.
    List,
    /// Forget the stored serial of the registry with this name, or with this key id (also
    /// one no longer configured).
    Reset(String),
}

/// Where the configuration comes from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ConfigSource {
    /// `--config F`.
    File(PathBuf),
    /// `--data-dir D`: `D/zaun-host.toml`.
    DataDir(PathBuf),
    /// Neither: `$ZAUN_HOST_CONFIG`, else [`DEFAULT_CONFIG`].
    Default,
}

/// The configuration file used when no option names one.
pub const DEFAULT_CONFIG: &str = "/etc/zaun-host/zaun-host.toml";

/// One parsed invocation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Command {
    /// `init --data-dir D [--config F] [--smp URL]... [--xftp URL]...`.
    Init {
        /// The new data directory.
        data_dir: PathBuf,
        /// Where to write the configuration (default `D/zaun-host.toml`).
        config: Option<PathBuf>,
        /// Chosen SMP servers (`run` refuses to start until there is at least one).
        smp: Vec<String>,
        /// Chosen XFTP servers.
        xftp: Vec<String>,
    },
    /// `run [--passphrase-file P]`: serve until killed or the SimpleX client stops.
    Run {
        /// The host's configuration.
        source: ConfigSource,
        /// `--passphrase-file P`: the store passphrase file, ahead of every other source.
        passphrase_file: Option<PathBuf>,
    },
    /// `address`: print the host's SimpleX address.
    Address(ConfigSource),
    /// `id`: print the host id and public key.
    Id(ConfigSource),
    /// `status [--passphrase-file P]`: check the installation; never prints secrets.
    Status {
        /// The host's configuration.
        source: ConfigSource,
        /// `--passphrase-file P`, as for `run`.
        passphrase_file: Option<PathBuf>,
    },
    /// `doctor [--passphrase-file P]`: offline, read-only checks reported as ok / warn /
    /// FAIL; never prints secrets.
    Doctor {
        /// The host's configuration.
        source: ConfigSource,
        /// `--passphrase-file P`, as for `run`.
        passphrase_file: Option<PathBuf>,
    },
    /// `backup DIR`: a consistent copy of the host's state into the new directory `DIR`,
    /// while `run` serves or not.
    Backup {
        /// The host's configuration.
        source: ConfigSource,
        /// The new backup directory.
        dir: PathBuf,
    },
    /// `restore DIR`: puts a backup back, with the host stopped, under a new incarnation.
    Restore {
        /// The host's configuration.
        source: ConfigSource,
        /// The backup directory.
        dir: PathBuf,
    },
    /// `export --community ID --out FILE --passphrase-file P`: one community to a bundle.
    Export {
        /// The host's configuration.
        source: ConfigSource,
        /// The community id (base64url).
        community: String,
        /// The new bundle file.
        out: PathBuf,
        /// The file holding the bundle passphrase (mode 0600).
        passphrase_file: PathBuf,
    },
    /// `import --passphrase-file P --approval A [--descriptor F] [--dry-run] FILE`: a bundle
    /// into this host.
    Import {
        /// The host's configuration.
        source: ConfigSource,
        /// The bundle file.
        bundle: PathBuf,
        /// The file holding the bundle passphrase (mode 0600).
        passphrase_file: PathBuf,
        /// The owner's descriptor and delegation naming this host, when the bundle predates
        /// them.
        descriptor: Option<PathBuf>,
        /// The owner's `ExportApproval` of this bundle (JSON `{bytes, sig}`); required
        /// unless `dry_run`.
        approval: Option<PathBuf>,
        /// `--dry-run`: verify the bundle and print what it would bring in, keeping nothing.
        dry_run: bool,
    },
    /// `purge --community ID --yes`: delete a community for good, with the host stopped.
    Purge {
        /// The host's configuration.
        source: ConfigSource,
        /// The community id (base64url).
        community: String,
        /// `--yes`: the operator means it.
        yes: bool,
    },
    /// `compact`: `VACUUM` `host.db` and truncate its WAL, with the host stopped.
    Compact(ConfigSource),
    /// `bot <subcommand> …`: manage hosted bots through the running host's control socket.
    Bot {
        /// The host's configuration.
        source: ConfigSource,
        /// What to ask the host.
        request: crate::control::BotRequest,
        /// `--yes`: install without the confirmation prompt.
        yes: bool,
        /// `--follow`: keep printing new log lines.
        follow: bool,
        /// `config --value-file KEY=FILE`: values read from files (`-`: stdin) rather than
        /// given on the command line, where `ps` and shell history would see them.
        value_files: Vec<(String, PathBuf)>,
    },
    /// `bot registry list | reset NAME`: the registries and their stored catalog serials, read
    /// from the configuration and the data directory (no running host needed).
    Registry {
        /// The host's configuration.
        source: ConfigSource,
        /// What to do.
        op: RegistryOp,
        /// `--yes`: reset without the confirmation prompt.
        yes: bool,
    },
    /// `help`, `-h`, `--help`.
    Help,
    /// `version`, `-V`, `--version`.
    Version,
}

/// The arguments do not form a command.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{0} (see `zaun-host help`)")]
pub struct ArgError(pub String);

fn err<T>(msg: impl Into<String>) -> Result<T, ArgError> {
    Err(ArgError(msg.into()))
}

/// Parses the arguments after the program name.
///
/// # Errors
/// [`ArgError`] for an unknown command or option, or a missing value.
pub fn parse(args: &[String]) -> Result<Command, ArgError> {
    let Some((command, rest)) = args.split_first() else {
        return Ok(Command::Help);
    };
    if command == "bot" {
        return super::bot_args::parse(rest);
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

#[derive(Debug, Default)]
struct Options {
    config: Option<PathBuf>,
    data_dir: Option<PathBuf>,
    smp: Vec<String>,
    xftp: Vec<String>,
    community: Option<PathBuf>,
    out: Option<PathBuf>,
    passphrase_file: Option<PathBuf>,
    descriptor: Option<PathBuf>,
    bundle: Option<PathBuf>,
    dir: Option<PathBuf>,
    dry_run: bool,
    yes: bool,
    approval: Option<PathBuf>,
}

impl Options {
    fn source(self) -> Result<ConfigSource, ArgError> {
        match (self.config, self.data_dir) {
            (Some(_), Some(_)) => err("give --config or --data-dir, not both"),
            (Some(f), None) => Ok(ConfigSource::File(f)),
            (None, Some(d)) => Ok(ConfigSource::DataDir(d)),
            (None, None) => Ok(ConfigSource::Default),
        }
    }

    /// `run`, `status`, `doctor`: the source and the store `--passphrase-file`.
    fn store(
        mut self,
        make: impl FnOnce(ConfigSource, Option<PathBuf>) -> Command,
    ) -> Result<Command, ArgError> {
        let passphrase_file = self.passphrase_file.take();
        Ok(make(self.source()?, passphrase_file))
    }

    fn backup(mut self, backup: bool) -> Result<Command, ArgError> {
        let Some(dir) = self.dir.take() else {
            return err("backup and restore need the backup directory");
        };
        let source = self.source()?;
        Ok(if backup {
            Command::Backup { source, dir }
        } else {
            Command::Restore { source, dir }
        })
    }

    fn export(mut self) -> Result<Command, ArgError> {
        let (Some(community), Some(out), Some(passphrase_file)) = (
            self.community.take(),
            self.out.take(),
            self.passphrase_file.take(),
        ) else {
            return err("export needs --community, --out and --passphrase-file");
        };
        let Some(community) = community.to_str().map(str::to_owned) else {
            return err("--community is not text");
        };
        Ok(Command::Export {
            source: self.source()?,
            community,
            out,
            passphrase_file,
        })
    }

    fn purge(mut self) -> Result<Command, ArgError> {
        let Some(community) = self.community.take() else {
            return err("purge needs --community");
        };
        let Some(community) = community.to_str().map(str::to_owned) else {
            return err("--community is not text");
        };
        let yes = self.yes;
        Ok(Command::Purge {
            source: self.source()?,
            community,
            yes,
        })
    }

    fn import(mut self) -> Result<Command, ArgError> {
        let (Some(bundle), Some(passphrase_file)) =
            (self.bundle.take(), self.passphrase_file.take())
        else {
            return err("import needs --passphrase-file and the bundle file");
        };
        let descriptor = self.descriptor.take();
        let approval = self.approval.take();
        let dry_run = self.dry_run;
        if approval.is_none() && !dry_run {
            return err("import needs --approval (the owner's signed export approval)");
        }
        Ok(Command::Import {
            source: self.source()?,
            bundle,
            passphrase_file,
            descriptor,
            approval,
            dry_run,
        })
    }

    fn init(self) -> Result<Command, ArgError> {
        let from_env = || std::env::var_os(DATA_DIR_ENV).map(PathBuf::from);
        let Some(data_dir) = self.data_dir.or_else(from_env) else {
            return err(format!("init needs --data-dir (or ${DATA_DIR_ENV})"));
        };
        Ok(Command::Init {
            data_dir,
            config: self.config,
            smp: self.smp,
            xftp: self.xftp,
        })
    }
}

/// The data directory `init` uses when `--data-dir` is not given (the container image sets it).
pub const DATA_DIR_ENV: &str = "ZAUN_HOST_DATA_DIR";

/// The text `zaun-host help` prints.
pub const USAGE: &str = "\
zaun-host: the Zaun community host over SimpleX (AGPL-3.0-only)

USAGE:
  zaun-host init --data-dir D [--smp smp://FP@HOST[:PORT]]... [--xftp xftp://...]... [--config F]
      Create D (host.key, secret.key and simplex.key mode 0600, host.db) and a config
      (default D/zaun-host.toml). Refuses to overwrite. Without --smp the host uses the
      official SimpleX servers (simplex-client's presets). D defaults to $ZAUN_HOST_DATA_DIR.
  zaun-host run     [--config F | --data-dir D] [--passphrase-file P]   Serve until killed
                                                                        (alias: serve)
  zaun-host address [--config F | --data-dir D]   Print the SimpleX address (after one run)
  zaun-host id      [--config F | --data-dir D]   Print the host id and public key
  zaun-host status  [--config F | --data-dir D] [--passphrase-file P]
      Check config, files and permissions
  zaun-host doctor  [--config F | --data-dir D] [--passphrase-file P]
      Offline, read-only checks (config, data directory modes, keys, lock, host.db
      schema and integrity, SimpleX store, relays, memory, disk encryption), each ok /
      warn / FAIL; exits non-zero on any FAIL. Connects to nothing; safe while `run` is
      serving.
  zaun-host backup  [--config F | --data-dir D] DIR
      Copy host.db and the SimpleX store (SQLite online backups), stored attachment
      files, bot storage and the key files into the new directory DIR (mode 0700). Safe
      while `run` is serving. The copy holds every secret: keep it encrypted.
  zaun-host restore [--config F | --data-dir D] DIR
      Put a backup back into the data directory, replacing what is there, and give
      host.db a new incarnation so clients resync. Stop `run` first.
  zaun-host export [--config F | --data-dir D] --community ID --out FILE --passphrase-file P
      Write one community (its members, roles, channels, bans, admission policy, history,
      audit log and stored attachment files) to a new bundle FILE, signed by this host and
      encrypted with the passphrase in P (mode 0600, at least 16 bytes). Invitation secrets
      never leave. Prints the manifest hash for the owner to approve. Stop `run` first.
  zaun-host import [--config F | --data-dir D] --passphrase-file P --approval A [--descriptor F] [--dry-run] FILE
      Load a bundle. A is the owner's export approval of this bundle (JSON `bytes`/`sig`,
      signed by the community's current root key over the manifest hash export printed).
      The owner's descriptor in force must delegate the community to this
      host: it is in the bundle when the owner published it on the old host before the
      export, else give it as F (JSON with `descriptor` and `delegation`). Stop `run` first.
      --dry-run checks everything (the approval only when given) and prints who could run
      the community and which bots come with what grants, then keeps nothing.
  zaun-host purge [--config F | --data-dir D] --community ID --yes
      Delete a community for good: every row (history, members, bans, audit log, bots),
      its attachment files and its bots' storage, then compact host.db. Stop `run` first.
      Copies members already received are not reachable from here.
  zaun-host compact [--config F | --data-dir D]
      VACUUM host.db and truncate its WAL, so deleted rows leave no copy in free pages.
      Stop `run` first.
  zaun-host bot search  [--registry NAME] [QUERY]
  zaun-host bot install --community ID [--registry NAME] [--prerelease] [--grant-all | --grant CAP,...] [--yes] APP_ID[@VERSION]
  zaun-host bot install --community ID [--sha3 HEX] [--grant-all | --grant CAP,...] [--yes] FILE|https-URL
      Without --grant, what the bot asks for is shown and granted on yes; --grant-all grants
      it without asking; --yes alone grants nothing (add grants later with `bot grant`).
  zaun-host bot list    [--community ID]
  zaun-host bot info    --community ID BOT
  zaun-host bot update  --community ID (BOT [FILE|https-URL] | --all) [--check] [--sha3 HEX]
  zaun-host bot registry list | reset NAME|KEY_ID [--yes]
  zaun-host bot grant   --community ID BOT [--permissions DECIMAL] [--capabilities CAP,...]
  zaun-host bot config  --community ID BOT [--set KEY=VALUE]... [--value-file KEY=FILE]...
                        [--unset KEY]... [--list]
      --value-file reads the value from FILE (- for stdin; one trailing newline dropped),
      for secrets that should not sit in shell history or the process list.
  zaun-host bot enable | disable | remove | logs [--follow]  --community ID BOT
      Hosted bots (ADR-0019), through the running host's control socket
      (<data_dir>/control.sock). BOT is its id or app id. install shows what the bot asks for
      in plain words and asks first unless --yes. config sets the settings the bot's
      manifest declares (secret values print as ••••). CAP: message_content, members,
      presence, timers, attachments, voice, dms, storage:<MiB>, network:<host>,
      local_network:<host:port>. Every bot option also takes --config F | --data-dir D.
      An argument with / or ending in .zbot is a file (write ./name for a file without
      .zbot), https://... is a URL, anything else is an app id resolved through the
      registries in [bots] (their signed catalogs are verified first). update without a
      package uses the registry the bot came from; --check only reports updates,
      advisories, yanks and revoked keys. An update that asks for more waits for the owner.
  zaun-host help | version

The config defaults to $ZAUN_HOST_CONFIG, else /etc/zaun-host/zaun-host.toml.
The store passphrase comes from --passphrase-file, else $ZAUN_HOST_PASSPHRASE, else
$CREDENTIALS_DIRECTORY/zaun-host-passphrase (systemd), else passphrase_file (default
<data_dir>/simplex.key), never the config itself. Nothing here prints keys, passphrases
or message content.
";
