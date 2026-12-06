//! The `zaun-host` command line: `init`, `run`, `address`, `id`, `status`, `doctor`,
//! `backup`, `restore`, `export`, `import`, `purge`, `compact`, `bot`, `help`.
//!
//! Output never contains keys, passphrases or message content. `address` prints the SimpleX
//! address on purpose (it is how owners and members connect); logs never do.

/// `println!` that ignores write errors, so `zaun-host status | head` never panics on a
/// closed pipe.
macro_rules! say {
    ($($arg:tt)*) => {{
        use std::io::Write as _;
        let _ = writeln!(std::io::stdout().lock(), $($arg)*);
    }};
}

pub mod args;
#[cfg(test)]
mod args_tests;
mod backup;
mod bot;
mod bot_args;
#[cfg(test)]
mod bot_args_tests;
mod doctor;
mod info;
mod init;
mod migrate;
mod purge;
mod registry;
mod run;

use std::path::PathBuf;
use std::process::ExitCode;

use args::{Command, ConfigSource, DEFAULT_CONFIG, USAGE};

use crate::config::FileConfig;
use crate::error::HostError;
use crate::layout::Layout;

/// The environment variable naming the configuration file.
pub const CONFIG_ENV: &str = "ZAUN_HOST_CONFIG";

/// Resolves where the configuration lives.
#[must_use]
pub fn config_path(source: &ConfigSource) -> PathBuf {
    match source {
        ConfigSource::File(f) => f.clone(),
        ConfigSource::DataDir(d) => Layout::new(d.clone()).config_file(),
        ConfigSource::Default => std::env::var_os(CONFIG_ENV)
            .map_or_else(|| PathBuf::from(DEFAULT_CONFIG), PathBuf::from),
    }
}

fn load(source: &ConfigSource) -> Result<(PathBuf, FileConfig), HostError> {
    let path = config_path(source);
    let config = FileConfig::load(&path)?;
    Ok((path, config))
}

/// Runs one invocation (`args` without the program name) and returns the exit code.
#[must_use]
pub fn main_with(args: &[String]) -> ExitCode {
    let command = match args::parse(args) {
        Ok(c) => c,
        Err(e) => {
            eprintln!("zaun-host: {e}");
            return ExitCode::from(2);
        }
    };
    let result = match command {
        Command::Help => {
            say!("{}", USAGE.trim_end());
            Ok(())
        }
        Command::Version => {
            say!("zaun-host {}", env!("CARGO_PKG_VERSION"));
            Ok(())
        }
        Command::Init {
            data_dir,
            config,
            smp,
            xftp,
        } => init::init(&data_dir, config, &smp, &xftp),
        Command::Run {
            source,
            passphrase_file,
        } => load(&source).and_then(|(_, mut c)| {
            c.passphrase_flag = passphrase_file;
            run::run(&c)
        }),
        Command::Address(source) => load(&source).and_then(|(_, c)| info::address(&c)),
        Command::Id(source) => load(&source).and_then(|(_, c)| info::id(&c)),
        Command::Status {
            source,
            passphrase_file,
        } => info::status(&config_path(&source), passphrase_file),
        Command::Doctor {
            source,
            passphrase_file,
        } => doctor::doctor(&config_path(&source), passphrase_file),
        Command::Backup { source, dir } => {
            load(&source).and_then(|(_, c)| backup::backup(&c, &dir))
        }
        Command::Restore { source, dir } => {
            load(&source).and_then(|(_, c)| backup::restore(&c, &dir))
        }
        Command::Export {
            source,
            community,
            out,
            passphrase_file,
        } => {
            load(&source).and_then(|(_, c)| migrate::export(&c, &community, &out, &passphrase_file))
        }
        Command::Import {
            source,
            bundle,
            passphrase_file,
            descriptor,
            approval,
            dry_run,
        } => load(&source).and_then(|(_, c)| {
            migrate::import(
                &c,
                &bundle,
                &passphrase_file,
                descriptor.as_deref(),
                approval.as_deref(),
                dry_run,
            )
        }),
        Command::Purge {
            source,
            community,
            yes,
        } => load(&source).and_then(|(_, c)| purge::purge(&c, &community, yes)),
        Command::Compact(source) => load(&source).and_then(|(_, c)| purge::compact(&c)),
        Command::Bot {
            source,
            request,
            yes,
            follow,
            value_files,
        } => load(&source).and_then(|(_, c)| {
            let request = bot::with_value_files(request, &value_files)?;
            bot::bot(&c, request, yes, follow)
        }),
        Command::Registry { source, op, yes } => {
            load(&source).and_then(|(_, c)| registry::registry(&c, &op, yes))
        }
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("zaun-host: {e}");
            ExitCode::FAILURE
        }
    }
}
