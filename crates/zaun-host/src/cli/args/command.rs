//! [`Command`]: one parsed invocation, and why arguments may not form one.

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

/// An `update` subcommand (ADR-0021).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UpdateOp {
    /// What is available and whether this install can take it.
    Check,
    /// Download, verify, try and install the newer release.
    Apply,
    /// Put back the version and databases from before the last update.
    Rollback,
    /// Run by the old binary on the new one before a swap: load the config and migrate the
    /// copy of `host.db` at this path. Not for operators.
    Preflight(PathBuf),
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
    /// `update check | apply | rollback`: the host's own updates (ADR-0021).
    Update {
        /// The host's configuration.
        source: ConfigSource,
        /// What to do.
        op: UpdateOp,
        /// `--channel stable|dev`, instead of `[update] channel`.
        channel: Option<crate::update::Channel>,
        /// `--yes`: no confirmation prompt.
        yes: bool,
    },
    /// `dev --bot FILE [--config KEY=VALUE]... [--data D]`: a throwaway local community
    /// for developing a bot, driven by JSON lines on standard input and output.
    Dev(crate::dev::DevOptions),
    /// `help`, `-h`, `--help`.
    Help,
    /// `version`, `-V`, `--version`.
    Version,
}

/// The arguments do not form a command.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{0} (see `zaun-host help`)")]
pub struct ArgError(pub String);

pub(super) fn err<T>(msg: impl Into<String>) -> Result<T, ArgError> {
    Err(ArgError(msg.into()))
}
