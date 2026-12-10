//! The self-update scenario (ADR-0021): the run starts on the previous stable release and
//! updates to the build under test the way `zaun-host update apply` does on a stopped host:
//! check a signed `release.json`, download and verify the tarball, try the new binary on a copy
//! of `host.db` (its `update preflight`), back up and swap. The new binary's first start is its
//! real trial, which reports healthy or rolls back by itself.
//!
//! The release key cannot sign here, so a local server (as in `tests/self_update.rs`) publishes
//! a release signed by a test key, and this build's updater, told to trust that key, applies it.

use std::collections::HashMap;
use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
use std::os::unix::fs::PermissionsExt as _;
use std::path::Path;
use std::process::Command;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use base64::Engine as _;
use ed25519_dalek::{Signer, SigningKey};
use sha2::{Digest, Sha256};
use zaun_community_engine::clock::SystemClock;
use zaun_host::layout::Layout;
use zaun_host::update::source::Http;
use zaun_host::update::state::{self, OutcomeKind, Paths};
use zaun_host::update::trust::ReleaseKey;
use zaun_host::update::{ARCH, Channel, UpdateConfig, Updater, Version, manifest::Verdict, swap};

use super::host::Stop;
use super::util::now_ms;
use super::world::World;

/// Serves `files` (path → body) over HTTP/1.1 on 127.0.0.1.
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

/// Publishes `binary` as release `version` (tarball as `docker.yml` packs it), signed by `key`.
fn publish(server: &Server, work: &Path, binary: &Path, version: &str, key: &SigningKey) {
    let name = format!("zaun-host-v{version}-{ARCH}-linux-musl");
    let dir = work.join(&name);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::copy(binary, dir.join("zaun-host")).unwrap();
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
    let gz = std::fs::read(work.join(&file)).unwrap();
    let sha: String = Sha256::digest(&gz)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    let channel = if version.contains("-dev.") {
        "dev"
    } else {
        "stable"
    };
    let manifest = format!(
        "{{\"format\":1,\"product\":\"zaun-host\",\"version\":\"{version}\",\"channel\":\"{channel}\",\
         \"date\":\"2026-12-11\",\"min_from\":\"0.8.0\",\"requires_manual\":false,\
         \"artifacts\":[{{\"arch\":\"{ARCH}\",\"file\":\"{file}\",\"size\":{},\"sha256\":\"{sha}\"}}]}}\n",
        gz.len()
    );
    let sig =
        base64::engine::general_purpose::STANDARD.encode(key.sign(manifest.as_bytes()).to_bytes());
    server.put("/zh/release.json", manifest.into_bytes());
    server.put("/zh/release.json.sig", format!("{sig}\n").into_bytes());
    server.put(&format!("/zh/{file}"), gz);
}

impl World {
    /// Stops the host (on the previous release), applies the update to the build under test,
    /// starts it, and waits for its trial to end.
    pub fn self_update(&mut self) {
        let Some((_, from)) = self.cfg.from.clone() else {
            return;
        };
        let to = Version::current();
        self.event(format!("self-update: {from} → {to}: stopping the host"));
        let t0 = now_ms();
        self.host.stop(Stop::Term);
        self.host_up = false;
        let result = (|| -> Result<(), String> {
            let from_v = Version::parse(&from).ok_or_else(|| format!("not a version: {from}"))?;
            let work = self.run.join("update-work");
            std::fs::create_dir_all(&work).unwrap();
            let server = Server::start();
            let key = SigningKey::from_bytes(&[0x5a; 32]);
            publish(&server, &work, &self.cfg.host_bin, &to.to_string(), &key);
            let keys: &'static [ReleaseKey] = Box::leak(Box::new([ReleaseKey {
                id: "soaktest",
                key: key.verifying_key().to_bytes(),
            }]));
            let config = UpdateConfig {
                url: Some(server.url("/zh/release.json")),
                ..UpdateConfig::default()
            };
            let updater = Updater {
                config,
                layout: Layout::new(&self.host.dir),
                fetch: Arc::new(
                    Http::with_loopback_http(Duration::from_secs(60)).map_err(|e| e.to_string())?,
                ),
                keys,
                current: from_v,
                clock: Arc::new(SystemClock),
            };
            let channel = if to.is_dev() {
                Channel::Dev
            } else {
                Channel::Stable
            };
            let checked = updater.check(channel).map_err(|e| format!("check: {e}"))?;
            if checked.verdict != Verdict::Newer {
                return Err(format!("check: {:?}, not newer", checked.verdict));
            }
            let release = checked.release.unwrap();
            let staged = updater
                .stage(&release, &self.host.config, false)
                .map_err(|e| {
                    format!("stage (download, verify, preflight on a copy of host.db): {e}")
                })?;
            swap::swap(&updater.layout, &staged, &self.host.exe, from_v)
                .map_err(|e| format!("swap: {e}"))?;
            Ok(())
        })();
        if let Err(e) = result {
            self.f.fail("update.outcome", format!("{from} → {to}: {e}"));
            self.start_host("after a failed update");
            self.disrupted("update (failed)", true);
            return;
        }
        let swapped_ms = now_ms() - t0;
        self.start_host("self-update trial");
        self.disrupted("self-update", true);
        let paths = Paths::new(&Layout::new(&self.host.dir));
        let mut outcome = None;
        let done = self.wait_until(240, |_| {
            let s = state::load_state(&paths);
            outcome = s.last.clone();
            outcome.is_some() && !paths.pending().exists()
        });
        let version = self.host.version();
        match (done, outcome) {
            (true, Some(o)) if o.kind == OutcomeKind::Updated && o.to == to.to_string() => {
                self.f.pass("update.outcome");
                self.event(format!(
                    "self-update: {} → {} healthy ({swapped_ms} ms to swap; running {version})",
                    o.from, o.to
                ));
            }
            (_, o) => {
                self.f.fail(
                    "update.outcome",
                    format!("{from} → {to}: outcome {o:?} (finished: {done}); running {version}"),
                );
            }
        }
    }
}
