//! Each check's ok and fail paths, on temporary data directories. No network: server
//! addresses are only parsed.

use std::fs::{File, Permissions};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

use super::{Env, Level, Report, checks, memory, render, servers};
use crate::cli::init::init;
use crate::keys::passphrase::Passphrase;
use crate::layout::Layout;
use crate::lock::StoreLock;

/// A syntactically valid fingerprint (32 bytes, base64url) that is no real server's.
const FP: &str = "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA=";

fn smp(host: &str) -> String {
    format!("smp://{FP}@{host}")
}

struct Fixture {
    _tmp: tempfile::TempDir,
    layout: Layout,
    config: PathBuf,
}

impl Fixture {
    /// `zaun-host init` with one non-loopback, non-preset SMP server.
    fn new() -> Self {
        Self::with_servers(&[smp("smp.example.org")], &[])
    }

    fn with_servers(smp: &[String], xftp: &[String]) -> Self {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join("data");
        init(&dir, None, smp, xftp).unwrap();
        let layout = Layout::new(&dir);
        // With ZAUN_HOST_PASSPHRASE set, init writes no file; the tests read the file.
        if !layout.passphrase_file().exists() {
            Passphrase::generate()
                .unwrap()
                .write_new(&layout.passphrase_file())
                .unwrap();
        }
        let config = layout.config_file();
        Self {
            _tmp: tmp,
            layout,
            config,
        }
    }

    fn run(&self) -> Report {
        checks(&self.config, &env())
    }
}

fn env() -> Env {
    Env {
        passphrase_env: false,
        meminfo: Some("MemTotal: 4000000 kB\nMemAvailable: 2097152 kB\n".to_owned()),
        ..Env::default()
    }
}

fn detail(report: &Report, label: &str) -> String {
    report
        .get(label)
        .unwrap_or_else(|| panic!("no check {label}: {report:?}"))
        .detail
        .clone()
}

#[test]
fn no_xftp_server_means_the_official_ones_only_with_the_official_smp_servers() {
    let official = Fixture::with_servers(&[], &[]).run();
    let line = detail(&official, "xftp_servers");
    assert!(line.contains("official SimpleX XFTP servers"), "{line}");
    assert!(line.contains("attachments on"), "{line}");
    let own = Fixture::new().run();
    let line = detail(&own, "xftp_servers");
    assert!(line.contains("attachments off"), "{line}");
}

fn level(report: &Report, label: &str) -> Level {
    report
        .get(label)
        .unwrap_or_else(|| panic!("no check {label}: {report:?}"))
        .level
}

fn chmod(path: &Path, mode: u32) {
    std::fs::set_permissions(path, Permissions::from_mode(mode)).unwrap();
}

/// Every file under `dir` with its size, mode and modification time.
fn snapshot(dir: &Path) -> Vec<(PathBuf, u64, u32, std::time::SystemTime)> {
    let mut out = Vec::new();
    let mut stack = vec![dir.to_owned()];
    while let Some(d) = stack.pop() {
        for entry in std::fs::read_dir(&d).unwrap() {
            let path = entry.unwrap().path();
            let meta = std::fs::symlink_metadata(&path).unwrap();
            if meta.is_dir() {
                stack.push(path.clone());
            }
            out.push((
                path,
                meta.len(),
                meta.permissions().mode(),
                meta.modified().unwrap(),
            ));
        }
    }
    out.sort();
    out
}

#[test]
fn a_fresh_init_has_no_failure_and_doctor_changes_nothing() {
    let f = Fixture::new();
    let before = snapshot(f.layout.dir());
    let report = f.run();
    assert_eq!(report.count(Level::Fail), 0, "{report:?}");
    assert_eq!(report.count(Level::Skip), 0, "{report:?}");
    for label in [
        "config",
        "smp_servers",
        "xftp_servers",
        "data_dir",
        "host.key",
        "secret.key",
        "store passphrase",
        "lock",
        "host.db",
        "host.db schema",
        "host.db integrity",
        "memory",
    ] {
        assert_eq!(level(&report, label), Level::Ok, "{label}: {report:?}");
    }
    // Not made until the first run.
    assert_eq!(level(&report, "simplex/"), Level::Warn);
    assert_eq!(level(&report, "address"), Level::Warn);
    assert_eq!(snapshot(f.layout.dir()), before, "doctor wrote nothing");
    assert!(!f.layout.simplex_dir().exists());
}

#[test]
fn the_report_never_shows_secrets_fingerprints_or_the_address() {
    let f = Fixture::new();
    std::fs::write(
        f.layout.address_file(),
        "simplex:/contact#/?v=2&smp=SECRETLINK\n",
    )
    .unwrap();
    let report = f.run();
    assert_eq!(level(&report, "address"), Level::Ok);
    let text = render(&f.config, &report);
    let passphrase = std::fs::read_to_string(f.layout.passphrase_file()).unwrap();
    assert!(!text.contains(passphrase.trim()));
    assert!(!text.contains("SECRETLINK"));
    assert!(!text.contains(FP.trim_end_matches('=')));
    assert!(text.contains("smp.example.org"));
    assert!(text.starts_with("doctor: "));
    assert!(text.ends_with("0 FAIL, 0 skipped"), "{text}");
}

#[test]
fn a_bad_config_fails_without_echoing_values_and_skips_the_rest() {
    let tmp = tempfile::tempdir().unwrap();
    let config = tmp.path().join("zaun-host.toml");
    std::fs::write(
        &config,
        format!(
            "data_dir = \"/nonexistent\"\nsmp_servers = [\"{}\"]\npassphrase = \"hunter2\"\n",
            smp("smp.example.org")
        ),
    )
    .unwrap();
    let report = checks(&config, &env());
    assert_eq!(level(&report, "config"), Level::Fail);
    assert!(!report.get("config").unwrap().detail.contains("hunter2"));
    for label in ["data_dir", "host.key", "host.db", "lock"] {
        assert_eq!(level(&report, label), Level::Skip, "{label}");
    }
    assert_eq!(
        level(&report, "memory"),
        Level::Ok,
        "independent checks still run"
    );
    let text = render(&config, &report);
    assert!(text.contains("  FAIL  config: "));
    assert!(!text.contains("hunter2"));

    let missing = checks(&tmp.path().join("absent.toml"), &env());
    assert_eq!(level(&missing, "config"), Level::Fail);
    // `doctor` itself turns a failure into a non-zero exit.
    assert!(super::doctor(&tmp.path().join("absent.toml"), None).is_err());
}

#[test]
fn an_empty_smp_list_is_reported_as_the_official_servers() {
    let f = Fixture::with_servers(&[], &[]);
    let report = f.run();
    let c = report.get("smp_servers").unwrap();
    assert_eq!(c.level, Level::Ok);
    assert!(
        c.detail.contains("official SimpleX servers"),
        "{}",
        c.detail
    );
}

#[test]
fn a_config_others_can_write_is_a_warning() {
    let f = Fixture::new();
    chmod(&f.config, 0o666);
    let report = f.run();
    assert_eq!(level(&report, "config"), Level::Ok);
    assert_eq!(level(&report, "config mode"), Level::Warn);
    chmod(&f.config, 0o644);
    assert!(f.run().get("config mode").is_none());
}

#[test]
fn the_data_directory_must_exist_and_stay_private() {
    let f = Fixture::new();
    chmod(f.layout.dir(), 0o755);
    assert_eq!(level(&f.run(), "data_dir"), Level::Fail, "run refuses it");
    chmod(f.layout.dir(), 0o777);
    assert_eq!(level(&f.run(), "data_dir"), Level::Fail);
    chmod(f.layout.dir(), 0o700);
    assert_eq!(level(&f.run(), "data_dir"), Level::Ok);

    let gone = Fixture::new();
    let config = gone.layout.dir().parent().unwrap().join("elsewhere.toml");
    std::fs::copy(&gone.config, &config).unwrap();
    std::fs::remove_dir_all(gone.layout.dir()).unwrap();
    let report = checks(&config, &env());
    assert_eq!(level(&report, "config"), Level::Ok);
    assert_eq!(level(&report, "data_dir"), Level::Fail);
    assert_eq!(level(&report, "host.key"), Level::Skip);
    assert_eq!(level(&report, "host.db"), Level::Skip);
}

#[test]
fn secret_files_readable_by_others_or_missing_fail() {
    let f = Fixture::new();
    chmod(&f.layout.host_key(), 0o644);
    chmod(&f.layout.passphrase_file(), 0o640);
    let report = f.run();
    assert_eq!(level(&report, "host.key"), Level::Fail);
    assert_eq!(level(&report, "store passphrase"), Level::Fail);
    chmod(&f.layout.host_key(), 0o400);
    chmod(&f.layout.passphrase_file(), 0o600);
    let report = f.run();
    assert_eq!(level(&report, "host.key"), Level::Ok);
    assert_eq!(level(&report, "store passphrase"), Level::Ok);
    std::fs::remove_file(f.layout.host_key()).unwrap();
    std::fs::remove_file(f.layout.passphrase_file()).unwrap();
    let report = f.run();
    assert_eq!(level(&report, "host.key"), Level::Fail);
    assert_eq!(level(&report, "store passphrase"), Level::Fail);
}

#[test]
fn host_db_mode_must_be_600() {
    let f = Fixture::new();
    chmod(&f.layout.host_db(), 0o644);
    assert_eq!(level(&f.run(), "host.db"), Level::Fail);
    chmod(&f.layout.host_db(), 0o400);
    assert_eq!(
        level(&f.run(), "host.db"),
        Level::Fail,
        "the engine wants 600"
    );
    chmod(&f.layout.host_db(), 0o600);
    assert_eq!(level(&f.run(), "host.db"), Level::Ok);
    std::fs::remove_file(f.layout.host_db()).unwrap();
    assert_eq!(level(&f.run(), "host.db"), Level::Fail);
}

fn set_user_version(path: &Path, version: i64) {
    let conn = rusqlite::Connection::open(path).unwrap();
    conn.pragma_update(None, "user_version", version).unwrap();
}

#[test]
fn host_db_schema_newer_fails_and_older_warns() {
    let f = Fixture::new();
    set_user_version(&f.layout.host_db(), 99);
    let report = f.run();
    assert_eq!(level(&report, "host.db"), Level::Ok);
    assert_eq!(level(&report, "host.db schema"), Level::Fail);
    set_user_version(&f.layout.host_db(), 0);
    assert_eq!(level(&f.run(), "host.db schema"), Level::Warn);
    set_user_version(&f.layout.host_db(), -1);
    assert_eq!(level(&f.run(), "host.db schema"), Level::Fail);
}

#[test]
fn a_damaged_host_db_fails() {
    let f = Fixture::new();
    std::fs::write(f.layout.host_db(), vec![0x5a; 8192]).unwrap();
    let report = f.run();
    assert_eq!(level(&report, "host.db"), Level::Fail, "{report:?}");

    // A real database whose pages after the first are damaged: the header still reads, so
    // the schema check runs, and integrity_check (or the read itself) notices.
    let g = Fixture::new();
    let mut bytes = std::fs::read(g.layout.host_db()).unwrap();
    let page = usize::from(u16::from_be_bytes([bytes[16], bytes[17]]));
    assert!(bytes.len() > 3 * page, "host.db has several pages");
    for start in (page..bytes.len()).step_by(page) {
        bytes[start..start + 16].fill(0xa5);
    }
    std::fs::write(g.layout.host_db(), bytes).unwrap();
    let report = g.run();
    assert_eq!(
        level(&report, "host.db"),
        Level::Ok,
        "the header still reads"
    );
    let integrity = report.get("host.db integrity").unwrap();
    assert_eq!(integrity.level, Level::Fail, "{report:?}");
    assert!(
        integrity.detail.starts_with("integrity_check"),
        "{}",
        integrity.detail
    );
}

#[test]
fn a_running_host_is_reported_and_its_store_is_not_disturbed() {
    let f = Fixture::new();
    let held = StoreLock::acquire(&f.layout.simplex_dir()).unwrap();
    let report = f.run();
    let lock = report.get("lock").unwrap();
    assert_eq!(lock.level, Level::Ok);
    assert!(lock.detail.starts_with("running"), "{}", lock.detail);
    assert_eq!(report.count(Level::Fail), 0, "{report:?}");
    drop(held);
    let lock = f.run();
    assert!(lock.get("lock").unwrap().detail.starts_with("not running"));
}

#[test]
fn another_simplex_client_on_the_store_is_a_warning() {
    let f = Fixture::new();
    std::fs::create_dir(f.layout.simplex_dir()).unwrap();
    chmod(&f.layout.simplex_dir(), 0o700);
    let lock = File::create(f.layout.simplex_dir().join("chat.db.lock")).unwrap();
    lock.try_lock().unwrap();
    assert_eq!(level(&f.run(), "lock"), Level::Warn);
    drop(lock);
    assert_eq!(level(&f.run(), "lock"), Level::Ok);
}

#[test]
fn the_simplex_store_is_checked_read_only() {
    let f = Fixture::new();
    let dir = f.layout.simplex_dir();
    std::fs::create_dir(&dir).unwrap();
    chmod(&dir, 0o700);
    let db = dir.join("chat.db");
    {
        let conn = rusqlite::Connection::open(&db).unwrap();
        conn.execute_batch(
            "PRAGMA journal_mode = WAL; CREATE TABLE t (x INTEGER); INSERT INTO t VALUES (1);",
        )
        .unwrap();
    }
    chmod(&db, 0o600);
    let before = snapshot(&dir);
    let report = f.run();
    assert_eq!(level(&report, "simplex/"), Level::Ok);
    assert_eq!(level(&report, "simplex/chat.db"), Level::Ok, "{report:?}");
    assert_eq!(snapshot(&dir), before, "doctor wrote nothing in simplex/");

    chmod(&db, 0o644);
    assert_eq!(level(&f.run(), "simplex/chat.db"), Level::Fail);
    chmod(&db, 0o600);
    std::fs::write(
        &db,
        b"not a database, just some bytes long enough to look odd",
    )
    .unwrap();
    assert_eq!(level(&f.run(), "simplex/chat.db"), Level::Fail);
    std::fs::remove_file(&db).unwrap();
    assert_eq!(level(&f.run(), "simplex/chat.db"), Level::Warn);

    chmod(&dir, 0o755);
    assert_eq!(level(&f.run(), "simplex/"), Level::Warn);
    chmod(&dir, 0o775);
    assert_eq!(level(&f.run(), "simplex/"), Level::Fail);
}

#[test]
fn preset_relays_are_noted_and_loopback_relays_are_warnings() {
    let xftp_preset = simplex_client::xftp::SIMPLEX[0].to_owned();
    let f = Fixture::with_servers(
        &[
            smp("smp.example.org"),
            smp("smp11.simplex.im"),
            smp("relay.SimplexOnFlux.com:5223"),
            smp("127.0.0.1:5223"),
        ],
        &[xftp_preset],
    );
    let report = f.run();
    assert_eq!(level(&report, "smp_servers"), Level::Ok);
    assert!(report.get("smp_servers[0]").is_none(), "an ordinary relay");
    for label in ["smp_servers[1]", "smp_servers[2]", "xftp_servers[0]"] {
        let c = report.get(label).unwrap();
        assert_eq!(c.level, Level::Ok, "{label}");
        assert!(c.detail.contains("preset server"), "{}", c.detail);
    }
    let lo = report.get("smp_servers[3]").unwrap();
    assert_eq!(lo.level, Level::Warn);
    assert!(lo.detail.contains("loopback"));
    assert_eq!(report.count(Level::Fail), 0, "warnings only: {report:?}");
}

#[test]
fn preset_and_loopback_hosts_are_matched_exactly() {
    assert!(servers::preset_host("simplex.im"));
    assert!(servers::preset_host("smp4.simplex.im"));
    assert!(servers::preset_host("XFTP1.SIMPLEXONFLUX.COM."));
    assert!(!servers::preset_host("notsimplex.im"));
    assert!(!servers::preset_host("simplex.im.example.org"));
    assert!(!servers::preset_host("smp.example.org"));
    assert!(servers::loopback_host("localhost"));
    assert!(servers::loopback_host("127.0.0.2"));
    assert!(servers::loopback_host("[::1]"));
    assert!(!servers::loopback_host("192.168.1.10"));
    assert!(!servers::loopback_host("smp.example.org"));
}

#[test]
fn memory_below_the_target_warns() {
    assert_eq!(
        memory::available_kib("MemTotal: 1 kB\nMemAvailable:  524288 kB\n"),
        Some(524_288)
    );
    assert_eq!(memory::available_kib("MemTotal: 1 kB\n"), None);
    let mut r = Report::default();
    memory::check(Some("MemAvailable: 524288 kB\n"), &mut r);
    memory::check(Some("MemAvailable: 524287 kB\n"), &mut r);
    memory::check(Some("MemFree: 1 kB\n"), &mut r);
    memory::check(None, &mut r);
    let levels: Vec<Level> = r.0.iter().map(|c| c.level).collect();
    assert_eq!(
        levels,
        [Level::Ok, Level::Warn, Level::Warn, Level::Warn],
        "{r:?}"
    );
}

#[test]
fn a_real_host_on_the_in_memory_server_passes_while_running_and_after() {
    use std::sync::Arc;
    use zaun_community_engine::Engine;
    use zaun_community_engine::clock::{Clock, SystemClock};

    let f = Fixture::new();
    let server = simplex_client::agent::testing::FakeSmp::new();
    let file = crate::config::FileConfig::load(&f.config).unwrap();
    let mut config = crate::HostConfig::from_file(&file).unwrap();
    config.smp_servers = vec![server.address().to_string()];
    let clock: Arc<dyn Clock> = Arc::new(SystemClock);
    let (db, key, engine_config, engine_clock) = (
        f.layout.host_db(),
        zaun_community_engine::HostKeys {
            host: config.host_key.clone(),
            secret: crate::keys::secret_file::load(&config.secret_key_file).unwrap(),
        },
        config.engine_config(),
        Arc::clone(&clock),
    );
    let host = crate::Host::start_on(
        config,
        clock,
        move || Ok(Engine::open(&db, key, engine_config, engine_clock)?),
        |b| b.start_in_memory(&server),
    )
    .unwrap();

    let running = f.run();
    assert!(running.get("lock").unwrap().detail.starts_with("running"));
    // simplex-client's own lock really has the name doctor looks for.
    assert_eq!(
        crate::lock::state(&f.layout.simplex_dir().join(super::files::CHAT_DB_LOCK)).unwrap(),
        crate::lock::LockState::Held
    );
    assert_eq!(level(&running, "host.db integrity"), Level::Ok);
    assert_eq!(level(&running, "simplex/chat.db"), Level::Ok, "{running:?}");
    assert_eq!(running.count(Level::Fail), 0, "{running:?}");
    // `backup` copies both live databases while the host serves (F9).
    let file = crate::config::FileConfig::load(&f.config).unwrap();
    let saved = f.layout.dir().parent().unwrap().join("backup");
    // A custom emoji image (§8.16) and a 1 MiB animated avatar (§8.3), which share the folder,
    // go with the backup and come back with the restore.
    let images = f
        .layout
        .simplex_dir()
        .join(crate::files::EXPRESSIONS)
        .join("c");
    std::fs::create_dir_all(&images).unwrap();
    std::fs::write(images.join("h"), b"an emoji").unwrap();
    let avatar = vec![7u8; 1 << 20];
    std::fs::write(images.join("a"), &avatar).unwrap();
    crate::cli::backup::backup(&file, &saved).unwrap();
    std::fs::remove_file(images.join("h")).unwrap();
    std::fs::remove_file(images.join("a")).unwrap();
    for copy in ["host.db", "simplex/chat.db", "host.key", "secret.key"] {
        let mode = std::fs::metadata(saved.join(copy))
            .unwrap()
            .permissions()
            .mode();
        assert_eq!(mode & 0o777, 0o600, "{copy}");
    }
    let opened = rusqlite::Connection::open(saved.join("simplex/chat.db")).unwrap();
    let check: String = opened
        .query_row("PRAGMA integrity_check", [], |r| r.get(0))
        .unwrap();
    assert_eq!(check, "ok");
    drop(opened);

    host.stop();
    let before = snapshot(f.layout.dir());
    let stopped = f.run();
    assert!(
        stopped
            .get("lock")
            .unwrap()
            .detail
            .starts_with("not running")
    );
    assert_eq!(level(&stopped, "simplex/chat.db"), Level::Ok, "{stopped:?}");
    assert_eq!(stopped.count(Level::Fail), 0, "{stopped:?}");
    assert_eq!(snapshot(f.layout.dir()), before, "doctor wrote nothing");
    // Restored with the host stopped, the store and host.db open again.
    crate::cli::restore::restore(&file, &saved).unwrap();
    assert_eq!(f.run().count(Level::Fail), 0);
    assert_eq!(std::fs::read(images.join("h")).unwrap(), b"an emoji");
    assert_eq!(std::fs::read(images.join("a")).unwrap(), avatar);
}

#[test]
fn a_killed_host_leaves_a_wal_that_doctor_reads_without_writing() {
    let f = Fixture::new();
    let db = f.layout.host_db();
    let side = |suffix: &str| {
        let mut p = db.as_os_str().to_owned();
        p.push(suffix);
        PathBuf::from(p)
    };
    let aside = f.layout.dir().parent().unwrap().join("aside");
    std::fs::create_dir(&aside).unwrap();
    {
        // A committed write still in the WAL, copied as a kill would leave it.
        let conn = rusqlite::Connection::open(&db).unwrap();
        conn.pragma_update(None, "wal_autocheckpoint", 0).unwrap();
        conn.execute_batch(
            "CREATE TABLE doctor_probe (x INTEGER); INSERT INTO doctor_probe VALUES (1);",
        )
        .unwrap();
        for suffix in ["", "-wal", "-shm"] {
            std::fs::copy(side(suffix), aside.join(format!("f{suffix}"))).unwrap();
        }
    }
    for suffix in ["", "-wal", "-shm"] {
        std::fs::copy(aside.join(format!("f{suffix}")), side(suffix)).unwrap();
    }
    std::fs::remove_dir_all(&aside).unwrap();
    assert!(std::fs::metadata(side("-wal")).unwrap().len() > 0);
    let before = snapshot(f.layout.dir());
    let report = f.run();
    assert_eq!(report.count(Level::Fail), 0, "{report:?}");
    assert_eq!(level(&report, "host.db integrity"), Level::Ok);
    // No file appears or goes, and the database and its WAL are untouched. SQLite may
    // rebuild the `-shm` wal-index, its shared-memory file, to read the WAL.
    let after = snapshot(f.layout.dir());
    let names = |v: &[(PathBuf, u64, u32, std::time::SystemTime)]| {
        v.iter().map(|e| e.0.clone()).collect::<Vec<_>>()
    };
    assert_eq!(names(&after), names(&before));
    let not_shm = |v: Vec<(PathBuf, u64, u32, std::time::SystemTime)>| {
        v.into_iter()
            .filter(|e| !e.0.to_string_lossy().ends_with("-shm"))
            .collect::<Vec<_>>()
    };
    assert_eq!(not_shm(after), not_shm(before), "only -shm may change");
}
