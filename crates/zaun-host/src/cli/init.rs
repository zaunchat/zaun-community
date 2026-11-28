//! `zaun-host init`: a new data directory with its host key, passphrase file, database and
//! configuration. Refuses to overwrite anything.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use zaun_community_engine::Engine;
use zaun_community_engine::clock::SystemClock;

use crate::config::{FileConfig, check_servers, render};
use crate::error::HostError;
use crate::layout::Layout;
use crate::passphrase::{PASSPHRASE_ENV, Passphrase};
use crate::{keyfile, private_file};

fn io(path: &Path) -> impl FnOnce(std::io::Error) -> HostError + '_ {
    move |source| HostError::Io {
        path: path.to_owned(),
        source,
    }
}

/// Makes `dir` (mode 0700) if it does not exist.
fn make_private_dir(dir: &Path) -> Result<(), HostError> {
    let mut builder = std::fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
    builder.create(dir).map_err(io(dir))
}

/// Runs `init`.
pub(super) fn init(
    data_dir: &Path,
    config: Option<PathBuf>,
    smp: &[String],
    xftp: &[String],
) -> Result<(), HostError> {
    let layout = Layout::new(data_dir);
    let config_path = config.unwrap_or_else(|| layout.config_file());
    // Validate the servers before touching the disk.
    let text = render(data_dir, smp, xftp);
    if smp.is_empty() {
        check_servers(smp, xftp)?;
    } else {
        FileConfig::parse(&text)?;
    }
    for existing in [layout.host_key(), layout.host_db(), config_path.clone()] {
        if existing.exists() {
            return Err(HostError::Io {
                path: existing,
                source: std::io::Error::new(
                    std::io::ErrorKind::AlreadyExists,
                    "already exists; init never overwrites",
                ),
            });
        }
    }
    make_private_dir(data_dir)?;
    let key = keyfile::create(&layout.host_key())?;
    let passphrase_note = if std::env::var_os(PASSPHRASE_ENV).is_some() {
        format!("store passphrase: from ${PASSPHRASE_ENV} (no file written)")
    } else {
        Passphrase::generate()?.write_new(&layout.passphrase_file())?;
        format!(
            "store passphrase: {} (mode 0600)",
            layout.passphrase_file().display()
        )
    };
    let clock = Arc::new(SystemClock);
    let engine = Engine::open(&layout.host_db(), key, Default::default(), clock)?;
    let host_id = engine.host_id().to_b64();
    drop(engine);
    if let Some(parent) = config_path.parent().filter(|p| !p.as_os_str().is_empty()) {
        std::fs::create_dir_all(parent).map_err(io(parent))?;
    }
    private_file::create(&config_path, text.as_bytes()).map_err(|e| HostError::Io {
        path: config_path.clone(),
        source: std::io::Error::other(e.to_string()),
    })?;
    say!("initialized {}", data_dir.display());
    say!("  host key:   {} (mode 0600)", layout.host_key().display());
    say!("  {passphrase_note}");
    say!("  database:   {}", layout.host_db().display());
    say!("  config:     {}", config_path.display());
    say!("  host id:    {host_id}");
    if smp.is_empty() {
        say!("no SMP server chosen: set smp_servers in the config; `run` refuses until then");
    }
    say!("next: zaun-host run --config {}", config_path.display());
    Ok(())
}
