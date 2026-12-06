//! The options one command was given, checked and turned into its [`Command`].

use std::path::PathBuf;

use super::command::{ArgError, Command, ConfigSource, err};

#[derive(Debug, Default)]
pub(super) struct Options {
    pub(super) config: Option<PathBuf>,
    pub(super) data_dir: Option<PathBuf>,
    pub(super) smp: Vec<String>,
    pub(super) xftp: Vec<String>,
    pub(super) community: Option<PathBuf>,
    pub(super) out: Option<PathBuf>,
    pub(super) passphrase_file: Option<PathBuf>,
    pub(super) descriptor: Option<PathBuf>,
    pub(super) bundle: Option<PathBuf>,
    pub(super) dir: Option<PathBuf>,
    pub(super) dry_run: bool,
    pub(super) yes: bool,
    pub(super) approval: Option<PathBuf>,
}

impl Options {
    pub(super) fn source(self) -> Result<ConfigSource, ArgError> {
        match (self.config, self.data_dir) {
            (Some(_), Some(_)) => err("give --config or --data-dir, not both"),
            (Some(f), None) => Ok(ConfigSource::File(f)),
            (None, Some(d)) => Ok(ConfigSource::DataDir(d)),
            (None, None) => Ok(ConfigSource::Default),
        }
    }

    /// `run`, `status`, `doctor`: the source and the store `--passphrase-file`.
    pub(super) fn store(
        mut self,
        make: impl FnOnce(ConfigSource, Option<PathBuf>) -> Command,
    ) -> Result<Command, ArgError> {
        let passphrase_file = self.passphrase_file.take();
        Ok(make(self.source()?, passphrase_file))
    }

    pub(super) fn backup(mut self, backup: bool) -> Result<Command, ArgError> {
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

    pub(super) fn export(mut self) -> Result<Command, ArgError> {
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

    pub(super) fn purge(mut self) -> Result<Command, ArgError> {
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

    pub(super) fn import(mut self) -> Result<Command, ArgError> {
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

    pub(super) fn init(self) -> Result<Command, ArgError> {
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
