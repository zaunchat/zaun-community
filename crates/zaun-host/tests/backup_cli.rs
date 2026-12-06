//! `zaun-host backup` and `zaun-host restore` (F9): a consistent private copy, put back with
//! the host stopped under a new incarnation, so clients resync instead of skipping the
//! events numbered again since the backup. No network.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::process::ExitCode;
use std::sync::Arc;

use zaun_community_engine::clock::SystemClock;
use zaun_community_engine::{Engine, EngineConfig, HostKeys};
use zaun_host::lock::StoreLock;
use zaun_host::{keyfile, secret_file};

fn cli(args: &[&str]) -> ExitCode {
    let owned: Vec<String> = args.iter().map(|s| (*s).to_owned()).collect();
    zaun_host::cli::main_with(&owned)
}

fn open(dir: &Path) -> Engine {
    let keys = HostKeys {
        host: keyfile::load(&dir.join("host.key")).unwrap(),
        secret: secret_file::load(&dir.join("secret.key")).unwrap(),
    };
    Engine::open(
        &dir.join("host.db"),
        keys,
        EngineConfig::default(),
        Arc::new(SystemClock),
    )
    .unwrap()
}

fn mode(path: &Path) -> u32 {
    std::fs::metadata(path).unwrap().permissions().mode() & 0o777
}

#[test]
fn a_backup_is_private_and_a_restore_brings_it_back_under_a_new_incarnation() {
    let root = tempfile::tempdir().unwrap();
    let data = root.path().join("data");
    let backup = root.path().join("backup");
    let (d, b) = (data.to_str().unwrap(), backup.to_str().unwrap());
    assert_eq!(cli(&["init", "--data-dir", d]), ExitCode::SUCCESS);
    let engine = open(&data);
    let (host_id, first) = (engine.host_id(), engine.incarnation());
    drop(engine);
    // Attachments and a bot's storage come along.
    let files = data.join("simplex/zaun-attachments/c1");
    std::fs::create_dir_all(&files).unwrap();
    std::fs::write(files.join("a1"), b"photo bytes").unwrap();
    let kv = data.join("bots/b1");
    std::fs::create_dir_all(&kv).unwrap();
    rusqlite::Connection::open(kv.join("kv.db"))
        .unwrap()
        .execute_batch("CREATE TABLE kv (k TEXT, v BLOB); INSERT INTO kv VALUES ('n', x'01');")
        .unwrap();

    // Works while a host holds the store.
    {
        let _running = StoreLock::acquire(&data.join("simplex")).unwrap();
        assert_eq!(cli(&["backup", "--data-dir", d, b]), ExitCode::SUCCESS);
    }
    assert_eq!(mode(&backup), 0o700);
    for f in [
        "host.db",
        "host.key",
        "secret.key",
        "simplex.key",
        "bots/b1/kv.db",
    ] {
        assert_eq!(mode(&backup.join(f)), 0o600, "{f}");
    }
    let photo = backup.join("simplex/zaun-attachments/c1/a1");
    assert_eq!(std::fs::read(&photo).unwrap(), b"photo bytes");
    // Never into an existing directory.
    assert_eq!(cli(&["backup", "--data-dir", d, b]), ExitCode::FAILURE);

    // Later changes, and a stale log beside host.db that must not be replayed.
    let mut engine = open(&data);
    let later = engine.regenerate_incarnation().unwrap();
    drop(engine);
    std::fs::remove_file(data.join("simplex/zaun-attachments/c1/a1")).unwrap();
    std::fs::write(data.join("host.db-wal"), b"not a log of the restored file").unwrap();

    // Refused while running; nothing is touched.
    {
        let _running = StoreLock::acquire(&data.join("simplex")).unwrap();
        assert_eq!(cli(&["restore", "--data-dir", d, b]), ExitCode::FAILURE);
    }
    assert_eq!(cli(&["restore", "--data-dir", d, b]), ExitCode::SUCCESS);
    let engine = open(&data);
    assert_eq!(engine.host_id(), host_id);
    let restored = engine.incarnation();
    assert_ne!(restored, first, "a restore is a new incarnation");
    assert_ne!(restored, later);
    drop(engine);
    let photo = data.join("simplex/zaun-attachments/c1/a1");
    assert_eq!(std::fs::read(&photo).unwrap(), b"photo bytes");
    assert_eq!(mode(&data.join("host.db")), 0o600);
}

#[test]
fn a_directory_that_is_not_a_backup_is_refused() {
    let root = tempfile::tempdir().unwrap();
    let data = root.path().join("data");
    let d = data.to_str().unwrap();
    assert_eq!(cli(&["init", "--data-dir", d]), ExitCode::SUCCESS);
    let empty = root.path().join("empty");
    std::fs::create_dir(&empty).unwrap();
    assert_eq!(
        cli(&["restore", "--data-dir", d, empty.to_str().unwrap()]),
        ExitCode::FAILURE
    );
    open(&data);
}
