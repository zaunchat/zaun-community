//! Self-update end to end (ADR-0021 §9): a local HTTP server publishes a signed `release.json`
//! and a tarball (made with `tar -czf`, as `docker.yml` does) of a stand-in binary; the host
//! checks, downloads, verifies, tries it on a copy of `host.db`, backs up and swaps it in, and
//! the new version's start ends healthy or rolls back. The restart (`exec`) is the one step
//! not run: each start is the library's `trial::on_start`, as `run` calls it.

use std::collections::HashMap;
use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use base64::Engine as _;
use ed25519_dalek::{Signer, SigningKey};
use sha2::{Digest, Sha256};
use zaun_community_engine::clock::SystemClock;
use zaun_host::layout::Layout;
use zaun_host::log::{Level, Logger};
use zaun_host::update::source::Http;
use zaun_host::update::state::{self, OutcomeKind, Paths};
use zaun_host::update::trial::{self, Start};
use zaun_host::update::trust::ReleaseKey;
use zaun_host::update::{
    ARCH, Channel, UpdateConfig, UpdateError, Updater, Version, manifest::Verdict, swap,
};

const NEW: &str = "99.0.0";

/// Serves `files` (path → body) over HTTP/1.1 on 127.0.0.1 until the test ends.
#[derive(Clone)]
struct Server {
    port: u16,
    files: Arc<Mutex<HashMap<String, Vec<u8>>>>,
}

impl Server {
    fn start() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let files: Arc<Mutex<HashMap<String, Vec<u8>>>> = Arc::default();
        let shared = Arc::clone(&files);
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(mut stream) = stream else { continue };
                let mut reader = BufReader::new(stream.try_clone().unwrap());
                let mut line = String::new();
                if reader.read_line(&mut line).is_err() {
                    continue;
                }
                loop {
                    let mut h = String::new();
                    if reader.read_line(&mut h).unwrap_or(0) == 0 || h == "\r\n" {
                        break;
                    }
                }
                let path = line.split_whitespace().nth(1).unwrap_or("/").to_owned();
                let body = shared.lock().unwrap().get(&path).cloned();
                let (status, body) = match body {
                    Some(b) => ("200 OK", b),
                    None => ("404 Not Found", b"not found".to_vec()),
                };
                let head = format!(
                    "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                );
                let _ = stream.write_all(head.as_bytes());
                let _ = stream.write_all(&body);
            }
        });
        Self { port, files }
    }

    fn put(&self, path: &str, body: Vec<u8>) {
        self.files.lock().unwrap().insert(path.to_owned(), body);
    }

    fn url(&self, path: &str) -> String {
        format!("http://127.0.0.1:{}{path}", self.port)
    }
}

/// A stand-in for a release binary: answers `version` with `says`, `update preflight` with
/// `preflight_exit`.
fn script(says: &str, preflight_exit: u8) -> Vec<u8> {
    format!(
        "#!/bin/sh\ncase \"$1\" in\n  version) echo \"zaun-host {says}\" ;;\n  \
         update) [ \"$2\" = preflight ] && [ -f \"$4\" ] || exit 9; exit {preflight_exit} ;;\n  \
         *) exit 1 ;;\nesac\n"
    )
    .into_bytes()
}

/// A release tarball as `docker.yml` packs it, holding `binary` as `zaun-host`.
fn tarball(work: &Path, binary: &[u8]) -> (String, Vec<u8>) {
    let name = format!("zaun-host-v{NEW}-{ARCH}-linux-musl");
    let dir = work.join(&name);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("zaun-host"), binary).unwrap();
    std::fs::set_permissions(
        dir.join("zaun-host"),
        std::fs::Permissions::from_mode(0o755),
    )
    .unwrap();
    std::fs::write(dir.join("LICENSE"), b"AGPL-3.0-only").unwrap();
    let file = format!("{name}.tar.gz");
    let ok = Command::new("tar")
        .arg("-C")
        .arg(work)
        .args(["-czf", &file, &name])
        .current_dir(work)
        .status()
        .unwrap()
        .success();
    assert!(ok, "tar");
    (file.clone(), std::fs::read(work.join(&file)).unwrap())
}

struct World {
    _tmp: tempfile::TempDir,
    work: PathBuf,
    layout: Layout,
    config_path: PathBuf,
    exe: PathBuf,
    server: Server,
    key: SigningKey,
    updater: Updater,
}

const OLD_BINARY: &[u8] = b"#!/bin/sh\necho 'zaun-host 0.8.1'\n";

fn world() -> World {
    let tmp = tempfile::tempdir().unwrap();
    let data = tmp.path().join("data");
    let init = zaun_host::cli::main_with(&[
        "init".to_owned(),
        "--data-dir".to_owned(),
        data.to_str().unwrap().to_owned(),
    ]);
    assert_eq!(init, ExitCode::SUCCESS);
    let bin = tmp.path().join("bin");
    std::fs::create_dir(&bin).unwrap();
    let exe = bin.join("zaun-host");
    std::fs::write(&exe, OLD_BINARY).unwrap();
    std::fs::set_permissions(&exe, std::fs::Permissions::from_mode(0o755)).unwrap();
    let work = tmp.path().join("work");
    std::fs::create_dir(&work).unwrap();
    let server = Server::start();
    let key = SigningKey::from_bytes(&[42; 32]);
    let keys: &'static [ReleaseKey] = Box::leak(Box::new([ReleaseKey {
        id: "testkey1",
        key: key.verifying_key().to_bytes(),
    }]));
    let config = UpdateConfig {
        url: Some(server.url("/zh/release.json")),
        ..UpdateConfig::default()
    };
    let updater = Updater {
        config,
        layout: Layout::new(&data),
        fetch: Arc::new(Http::with_loopback_http(Duration::from_secs(30)).unwrap()),
        keys,
        current: Version::parse("0.8.1").unwrap(),
        clock: Arc::new(SystemClock),
    };
    World {
        layout: Layout::new(&data),
        config_path: data.join("zaun-host.toml"),
        _tmp: tmp,
        work,
        exe,
        server,
        key,
        updater,
    }
}

impl World {
    /// Publishes a release of `binary`; `edit` may change the manifest text before signing.
    fn publish(&self, binary: &[u8], edit: impl Fn(String) -> String) {
        let (file, gz) = tarball(&self.work, binary);
        let sha: String = Sha256::digest(&gz)
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect();
        let manifest = edit(format!(
            "{{\"format\":1,\"product\":\"zaun-host\",\"version\":\"{NEW}\",\"channel\":\"stable\",\
             \"date\":\"2026-12-10\",\"min_from\":\"0.8.0\",\"requires_manual\":false,\
             \"artifacts\":[{{\"arch\":\"{ARCH}\",\"file\":\"{file}\",\"size\":{},\"sha256\":\"{sha}\"}}]}}\n",
            gz.len()
        ));
        let sig = base64::engine::general_purpose::STANDARD
            .encode(self.key.sign(manifest.as_bytes()).to_bytes());
        self.server.put("/zh/release.json", manifest.into_bytes());
        self.server
            .put("/zh/release.json.sig", format!("{sig}\n").into_bytes());
        self.server.put(&format!("/zh/{file}"), gz);
    }

    /// Check, stage (download, verify, preflight) and swap, as `update apply` on a stopped
    /// host does.
    fn apply(&self) -> Result<(), UpdateError> {
        let checked = self.updater.check(Channel::Stable)?;
        assert_eq!(checked.verdict, Verdict::Newer);
        let release = checked.release.unwrap();
        let staged = self.updater.stage(&release, &self.config_path, false)?;
        swap::swap(&self.layout, &staged, &self.exe, self.updater.current)
    }

    fn start(&self, version: &str) -> Start {
        trial::on_start(
            &self.layout,
            Version::parse(version).unwrap(),
            Arc::new(SystemClock),
            Logger::new(Level::Off),
        )
        .unwrap()
    }

    fn exe_bytes(&self) -> Vec<u8> {
        std::fs::read(&self.exe).unwrap()
    }

    /// Changes host.db as a new version's migration would.
    fn migrate(&self) {
        let conn = rusqlite::Connection::open(self.layout.host_db()).unwrap();
        conn.execute_batch("CREATE TABLE from_the_new_version(x); PRAGMA user_version = 9999;")
            .unwrap();
    }

    fn migrated(&self) -> bool {
        let conn = rusqlite::Connection::open(self.layout.host_db()).unwrap();
        conn.query_row(
            "SELECT count(*) FROM sqlite_master WHERE name = 'from_the_new_version'",
            [],
            |r| r.get::<_, i64>(0),
        )
        .unwrap()
            == 1
    }
}

#[test]
fn a_failed_first_start_rolls_back_the_binary_and_the_database() {
    let w = world();
    let new = script(NEW, 0);
    w.publish(&new, |m| m);
    w.apply().unwrap();
    assert_eq!(w.exe_bytes(), new, "swapped");
    // The new version's start: a trial, which migrates and then fails.
    let Start::Trial(t) = w.start(NEW) else {
        panic!("a trial")
    };
    w.migrate();
    let exe = t.failed("the SimpleX store did not open").unwrap();
    assert_eq!(exe, w.exe);
    assert_eq!(w.exe_bytes(), OLD_BINARY, "the old binary is back");
    assert!(!w.migrated(), "host.db is the one from before the update");
    let paths = Paths::new(&w.layout);
    let s = state::load_state(&paths);
    assert_eq!(s.skipped, [NEW]);
    let last = s.last.unwrap();
    assert_eq!(
        (last.kind, last.to.as_str()),
        (OutcomeKind::RolledBack, NEW)
    );
    assert!(!paths.pending().exists() && !paths.previous().exists());
    assert!(
        matches!(w.start("0.8.1"), Start::Normal),
        "the old one starts as usual"
    );
    assert!(w.updater.skipped(Version::parse(NEW).unwrap()));
}

#[test]
fn a_start_that_died_mid_trial_rolls_back_at_the_next_start() {
    let w = world();
    w.publish(&script(NEW, 0), |m| m);
    w.apply().unwrap();
    let Start::Trial(t) = w.start(NEW) else {
        panic!("a trial")
    };
    w.migrate();
    drop(t); // killed, or its watchdog restarted it
    let Start::RolledBack(exe) = w.start(NEW) else {
        panic!("rolled back")
    };
    assert_eq!(exe, w.exe);
    assert_eq!(w.exe_bytes(), OLD_BINARY);
    assert!(!w.migrated());
}

#[test]
fn a_healthy_start_keeps_the_update_and_a_rollback_by_hand_undoes_it() {
    let w = world();
    let new = script(NEW, 0);
    w.publish(&new, |m| m);
    w.apply().unwrap();
    let Start::Trial(t) = w.start(NEW) else {
        panic!("a trial")
    };
    w.migrate();
    t.healthy().unwrap();
    let paths = Paths::new(&w.layout);
    assert!(!paths.pending().exists());
    assert_eq!(
        state::load_state(&paths).last.unwrap().kind,
        OutcomeKind::Updated
    );
    assert!(
        matches!(w.start(NEW), Start::Normal),
        "the next start is a plain one"
    );
    assert_eq!(w.exe_bytes(), new);
    assert!(w.migrated());
    // Nothing newer than what runs now.
    let mut newer = w.updater.clone();
    newer.current = Version::parse(NEW).unwrap();
    assert_eq!(
        newer.check(Channel::Stable).unwrap().verdict,
        Verdict::UpToDate
    );
    // `zaun-host update rollback`.
    swap::roll_back(&w.layout, OutcomeKind::RolledBackByHand, "test", true, 0).unwrap();
    assert_eq!(w.exe_bytes(), OLD_BINARY);
    assert!(!w.migrated());
}

#[test]
fn a_tampered_release_replaces_nothing() {
    let w = world();
    let staged = Paths::new(&w.layout).staged();
    // A tarball that is not the one the signed manifest names.
    w.publish(&script(NEW, 0), |m| m);
    let gz_path = format!("/zh/zaun-host-v{NEW}-{ARCH}-linux-musl.tar.gz");
    let mut gz = w.server.files.lock().unwrap()[&gz_path].clone();
    let last = gz.len() - 1;
    gz[last] ^= 0x55;
    w.server.put(&gz_path, gz);
    assert!(matches!(w.apply(), Err(UpdateError::Digest(_))));
    // A manifest changed after signing.
    w.publish(&script(NEW, 0), |m| m);
    let m = w.server.files.lock().unwrap()["/zh/release.json"].clone();
    let changed = String::from_utf8(m).unwrap().replace("0.8.0", "0.1.0");
    w.server.put("/zh/release.json", changed.into_bytes());
    assert!(matches!(
        w.updater.check(Channel::Stable),
        Err(UpdateError::Signature(_))
    ));
    // A binary that is not the version it claims, and one whose preflight fails.
    w.publish(&script("98.0.0", 0), |m| m);
    assert!(matches!(w.apply(), Err(UpdateError::Preflight(_))));
    w.publish(&script(NEW, 3), |m| m);
    assert!(matches!(w.apply(), Err(UpdateError::Preflight(_))));
    assert_eq!(w.exe_bytes(), OLD_BINARY);
    assert!(!staged.exists(), "nothing staged");
    assert!(!Paths::new(&w.layout).pending().exists());
}

#[test]
fn a_release_needing_a_manual_step_or_older_than_this_host_is_not_taken() {
    let w = world();
    w.publish(&script(NEW, 0), |m| {
        m.replace("\"requires_manual\":false", "\"requires_manual\":true")
    });
    assert!(matches!(
        w.updater.check(Channel::Stable).unwrap().verdict,
        Verdict::Manual(_)
    ));
    w.publish(&script(NEW, 0), |m| {
        m.replace("\"min_from\":\"0.8.0\"", "\"min_from\":\"0.9.0\"")
    });
    assert!(matches!(
        w.updater.check(Channel::Stable).unwrap().verdict,
        Verdict::Manual(_)
    ));
    let mut newer = w.updater.clone();
    newer.current = Version::parse("100.0.0").unwrap();
    w.publish(&script(NEW, 0), |m| m);
    assert_eq!(
        newer.check(Channel::Stable).unwrap().verdict,
        Verdict::UpToDate
    );
}

/// The real binary, started after a swap whose new version cannot start (its passphrase file
/// is gone): it rolls back and `exec`s the old binary with the same arguments.
#[test]
fn the_real_binary_rolls_back_and_execs_the_old_one() {
    let w = world();
    let data = w.layout.dir().to_owned();
    let current = env!("CARGO_PKG_VERSION");
    // The "new" version is this build, installed where the old one was.
    std::fs::copy(env!("CARGO_BIN_EXE_zaun-host"), &w.exe).unwrap();
    // The "old" one records how it was started.
    let marker = w.work.join("old-ran");
    let old = format!("#!/bin/sh\nprintf '%s ' \"$@\" > '{}'\n", marker.display());
    let paths = Paths::new(&w.layout);
    let prev = paths.previous();
    std::fs::create_dir_all(prev.join("backup")).unwrap();
    std::fs::write(prev.join("zaun-host"), old.as_bytes()).unwrap();
    std::fs::set_permissions(
        prev.join("zaun-host"),
        std::fs::Permissions::from_mode(0o755),
    )
    .unwrap();
    let conn = rusqlite::Connection::open(w.layout.host_db()).unwrap();
    let backup = prev.join("backup").join("host.db");
    conn.execute("VACUUM INTO ?1", [backup.to_str().unwrap()])
        .unwrap();
    drop(conn);
    std::fs::set_permissions(&backup, std::fs::Permissions::from_mode(0o600)).unwrap();
    state::write(
        &prev.join("info.json"),
        &swap::Previous {
            version: "0.8.0".into(),
            replaced_by: current.into(),
            exe: w.exe.clone(),
        },
    )
    .unwrap();
    state::write(
        &paths.pending(),
        &state::Pending {
            from: "0.8.0".into(),
            to: current.into(),
            exe: w.exe.clone(),
            phase: state::Phase::Swapped,
            detail: String::new(),
        },
    )
    .unwrap();
    std::fs::remove_file(data.join("simplex.key")).unwrap();
    let out = Command::new(&w.exe)
        .args(["run", "--data-dir", data.to_str().unwrap()])
        .env_remove("ZAUN_HOST_PASSPHRASE")
        .env_remove("CREDENTIALS_DIRECTORY")
        .output()
        .unwrap();
    let log = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "the old binary ran: {log}");
    assert!(log.contains("rolling back to 0.8.0"), "{log}");
    assert_eq!(
        std::fs::read_to_string(&marker).unwrap(),
        format!("run --data-dir {} ", data.display()),
        "exec'd with the same arguments"
    );
    assert_eq!(
        std::fs::read_to_string(&w.exe).unwrap(),
        old,
        "the old binary is back"
    );
    let s = state::load_state(&paths);
    assert_eq!(s.skipped, [current]);
    assert!(!paths.pending().exists());
}
