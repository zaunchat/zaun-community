//! `zaun-host init`: a new data directory with its host key, passphrase file, database and
//! configuration. Refuses to overwrite anything; when it fails part-way it removes what it
//! wrote, so it can simply be run again.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use zaun_community_engine::clock::SystemClock;
use zaun_community_engine::{Engine, HostKeys};

use crate::cli::say::say;
use crate::config::{FileConfig, render};
use crate::error::HostError;
use crate::keys::passphrase::{Passphrase, PassphraseSource};
use crate::keys::{keyfile, private_file, secret_file};
use crate::layout::Layout;

fn io(path: &Path) -> impl FnOnce(std::io::Error) -> HostError + '_ {
    move |source| HostError::Io {
        path: path.to_owned(),
        source,
    }
}

/// Makes `dir` (mode 0700), or closes an existing one of ours to group and others (a volume
/// mount often starts 0755); `run` refuses anything looser.
fn make_private_dir(dir: &Path) -> Result<(), HostError> {
    let mut builder = std::fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
    builder.create(dir).map_err(io(dir))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let meta = std::fs::metadata(dir).map_err(io(dir))?;
        private_file::check_owner(dir, &meta)?;
        if meta.permissions().mode() & 0o077 != 0 {
            std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700))
                .map_err(io(dir))?;
        }
    }
    Ok(())
}

/// What this `init` created, removed again if it fails.
#[derive(Default)]
struct Created(Vec<PathBuf>);

impl Created {
    fn undo(&self) {
        for path in self.0.iter().rev() {
            let _ = std::fs::remove_file(path);
        }
    }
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
    FileConfig::parse(&text)?;
    for existing in [
        layout.host_key(),
        layout.secret_key(),
        layout.host_db(),
        config_path.clone(),
    ] {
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
    let mut created = Created::default();
    let (host_id, passphrase_note) = match write_all(&layout, &config_path, &text, &mut created) {
        Ok(done) => done,
        Err(e) => {
            created.undo();
            return Err(e);
        }
    };
    say!("initialized {}", data_dir.display());
    say!("  host key:   {} (mode 0600)", layout.host_key().display());
    say!(
        "  secret key: {} (mode 0600)",
        layout.secret_key().display()
    );
    say!("  {passphrase_note}");
    say!("  database:   {}", layout.host_db().display());
    say!("  config:     {}", config_path.display());
    say!("  host id:    {host_id}");
    if smp.is_empty() {
        say!("  servers:    the official SimpleX servers (no --smp given)");
    }
    say!("next: zaun-host run --config {}", config_path.display());
    Ok(())
}

/// The key, passphrase, database and configuration; each file goes into `created` as soon as
/// it exists.
fn write_all(
    layout: &Layout,
    config_path: &Path,
    text: &str,
    created: &mut Created,
) -> Result<(String, String), HostError> {
    let key = keyfile::create(&layout.host_key())?;
    created.0.push(layout.host_key());
    let secret = secret_file::create(&layout.secret_key())?;
    created.0.push(layout.secret_key());
    let passphrase_file = layout.passphrase_file();
    let source = PassphraseSource::current(None, &passphrase_file);
    let passphrase_note = if source.external() {
        format!(
            "store passphrase: from {} (no file written)",
            source.describe()
        )
    } else if passphrase_file.exists() {
        // Left by an earlier init that failed later, or put there by hand: it may already
        // seal a store, so it is kept, never replaced, and must be a valid passphrase file.
        Passphrase::read_file(&passphrase_file)?;
        format!(
            "store passphrase: {} (kept: it was already there)",
            passphrase_file.display()
        )
    } else {
        Passphrase::generate()?.write_new(&passphrase_file)?;
        created.0.push(passphrase_file.clone());
        format!(
            "store passphrase: {} (mode 0600)",
            passphrase_file.display()
        )
    };
    let db = layout.host_db();
    created.0.extend([
        db.clone(),
        db.with_extension("db-wal"),
        db.with_extension("db-shm"),
    ]);
    let keys = HostKeys { host: key, secret };
    let engine = Engine::open(&db, keys, Default::default(), Arc::new(SystemClock))?;
    let host_id = engine.host_id().to_b64();
    drop(engine);
    if let Some(parent) = config_path.parent().filter(|p| !p.as_os_str().is_empty()) {
        std::fs::create_dir_all(parent).map_err(io(parent))?;
    }
    private_file::create(config_path, text.as_bytes()).map_err(|e| HostError::Io {
        path: config_path.to_owned(),
        source: std::io::Error::other(e.to_string()),
    })?;
    Ok((host_id, passphrase_note))
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use std::os::unix::fs::PermissionsExt;

    use super::*;

    #[test]
    fn a_failed_init_leaves_nothing_behind_and_can_run_again() {
        let root = tempfile::tempdir().unwrap();
        let dir = root.path().join("data");
        // The config's parent is a file, so writing the config (the last step) fails.
        let blocker = root.path().join("blocker");
        std::fs::write(&blocker, b"").unwrap();
        assert!(init(&dir, Some(blocker.join("zaun-host.toml")), &[], &[]).is_err());
        let layout = Layout::new(&dir);
        for left in [
            layout.host_key(),
            layout.secret_key(),
            layout.passphrase_file(),
            layout.host_db(),
        ] {
            assert!(!left.exists(), "{} left behind", left.display());
        }
        init(&dir, None, &[], &[]).unwrap();
        assert!(layout.host_key().exists() && layout.config_file().exists());
    }

    #[test]
    fn a_leftover_passphrase_file_is_kept_and_a_loose_data_dir_is_closed() {
        let root = tempfile::tempdir().unwrap();
        let dir = root.path().join("data");
        std::fs::create_dir(&dir).unwrap();
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o755)).unwrap();
        let layout = Layout::new(&dir);
        let pass = Passphrase::generate().unwrap();
        pass.write_new(&layout.passphrase_file()).unwrap();
        init(&dir, None, &[], &[]).unwrap();
        let mode = std::fs::metadata(&dir).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o700);
        let kept = Passphrase::read_file(&layout.passphrase_file()).unwrap();
        assert_eq!(kept.expose(), pass.expose());
    }
}
