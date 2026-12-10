//! The `zaun-host` process under test: init, run, stop (SIGTERM as systemd does, or SIGKILL),
//! its operator CLI (`bot …`) and its resource use read from `/proc`.

use std::fs::OpenOptions;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};

use serde_json::Value;
use zaun_community_protocol::b64;
use zaun_community_protocol::ids::CommunityId;
use zaun_community_protocol::keys::PublicKey;

use super::util::{now_ms, sleep_ms};

/// How a run ends.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stop {
    /// SIGTERM (systemd's stop; `run` keeps the default action, crash-safe by design).
    Term,
    /// SIGKILL: a crash.
    Kill,
}

/// One data directory and, while it runs, its process. The binary is a copy in the run
/// directory (`bin/zaun-host`), which a self-update replaces.
pub struct HostCtl {
    /// The binary started (`bin/zaun-host` under the run directory).
    pub exe: PathBuf,
    pub dir: PathBuf,
    pub config: PathBuf,
    logs: PathBuf,
    child: Option<Child>,
    /// Starts so far (names the log files `host-<n>.log`).
    pub starts: u32,
    /// When the current process started.
    pub started_ms: u64,
}

fn cli(bin: &Path, args: &[&str]) -> Result<String, String> {
    let out = Command::new(bin)
        .args(args)
        .env_remove("ZAUN_HOST_PASSPHRASE")
        .output()
        .map_err(|e| format!("zaun-host {args:?}: {e}"))?;
    let text = String::from_utf8_lossy(&out.stdout).into_owned();
    if out.status.success() {
        Ok(text)
    } else {
        Err(format!(
            "zaun-host {args:?} failed: {text}{}",
            String::from_utf8_lossy(&out.stderr)
        ))
    }
}

/// Copies `from` to `to` (mode 0755).
pub fn install_binary(from: &Path, to: &Path) {
    use std::os::unix::fs::PermissionsExt as _;
    std::fs::create_dir_all(to.parent().unwrap()).unwrap();
    let tmp = to.with_extension("new");
    std::fs::copy(from, &tmp).unwrap();
    std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o755)).unwrap();
    std::fs::rename(&tmp, to).unwrap();
}

impl HostCtl {
    /// `zaun-host init` with `bin` (copied to `run/bin/zaun-host`) on `smp` (and `xftp`),
    /// creation allow-listed to `allow`, unsigned bot packages allowed (the recorder),
    /// update checks off (the soak applies its update itself) and a 30 s health window.
    pub fn init(bin: &Path, run: &Path, smp: &str, xftp: Option<&str>, allow: CommunityId) -> Self {
        let exe = run.join("bin/zaun-host");
        install_binary(bin, &exe);
        let dir = run.join("host");
        let d = dir.to_str().unwrap();
        let mut args = vec!["init", "--data-dir", d, "--smp", smp];
        if let Some(x) = xftp {
            args.extend(["--xftp", x]);
        }
        cli(&exe, &args).unwrap();
        let config = dir.join("zaun-host.toml");
        let text = std::fs::read_to_string(&config).unwrap();
        let mut edited = text
            .replace(
                "community_creation = \"closed\"",
                "community_creation = \"allow_list\"",
            )
            .replace(
                "creation_allow_list = []",
                &format!("creation_allow_list = [\"{}\"]", allow.to_b64()),
            )
            .replace("mode = \"notify\"", "mode = \"off\"");
        assert!(
            edited.contains("community_creation = \"allow_list\""),
            "the rendered config changed shape"
        );
        if edited.contains("\n[update]") && !edited.contains("health_secs") {
            edited = edited.replace("\n[update]\n", "\n[update]\nhealth_secs = 30\n");
        }
        edited.push_str("\n[bots]\nallow_unsigned = true\n");
        std::fs::write(&config, edited).unwrap();
        let logs = run.join("logs");
        std::fs::create_dir_all(&logs).unwrap();
        Self {
            exe,
            dir,
            config,
            logs,
            child: None,
            starts: 0,
            started_ms: 0,
        }
    }

    /// `zaun-host id`: the host id and its public key.
    pub fn id(&self) -> (String, PublicKey) {
        let out = cli(
            &self.exe,
            &["id", "--config", self.config.to_str().unwrap()],
        )
        .unwrap();
        let field = |name: &str| {
            out.lines()
                .find_map(|l| l.strip_prefix(name))
                .map(|v| v.trim().to_owned())
                .unwrap_or_else(|| panic!("no {name} in {out}"))
        };
        let key = b64::decode(&field("public_key:")).unwrap();
        (field("host_id:"), PublicKey::from_bytes(&key).unwrap())
    }

    /// `zaun-host version` of the binary in place.
    pub fn version(&self) -> String {
        cli(&self.exe, &["version"])
            .map(|s| s.trim().to_owned())
            .unwrap_or_else(|e| e)
    }

    pub fn log_path(&self, n: u32) -> PathBuf {
        self.logs.join(format!("host-{n}.log"))
    }

    /// Every log file written so far.
    pub fn log_paths(&self) -> Vec<PathBuf> {
        (1..=self.starts).map(|n| self.log_path(n)).collect()
    }

    /// Starts `run` and waits (≤ `secs`) for its address. Returns the address and the ms
    /// taken, or why it did not come up.
    pub fn start(&mut self, secs: u64) -> Result<(String, u64), String> {
        assert!(self.child.is_none(), "already running");
        self.starts += 1;
        let address_file = self.dir.join("address");
        let _ = std::fs::remove_file(&address_file);
        let log = OpenOptions::new()
            .create(true)
            .append(true)
            .open(self.log_path(self.starts))
            .unwrap();
        let t0 = now_ms();
        let mut child = Command::new(&self.exe)
            .args(["run", "--config", self.config.to_str().unwrap()])
            .env_remove("ZAUN_HOST_PASSPHRASE")
            .env("RUST_BACKTRACE", "1")
            .stdout(Stdio::from(log.try_clone().unwrap()))
            .stderr(Stdio::from(log))
            .spawn()
            .map_err(|e| format!("spawn: {e}"))?;
        while now_ms() < t0 + secs * 1000 {
            if let Some(status) = child.try_wait().unwrap() {
                return Err(format!("zaun-host run exited early: {status}"));
            }
            if let Ok(text) = std::fs::read_to_string(&address_file)
                && text.ends_with('\n')
            {
                self.child = Some(child);
                self.started_ms = now_ms();
                return Ok((text.trim().to_owned(), now_ms() - t0));
            }
            sleep_ms(50);
        }
        let _ = child.kill();
        let _ = child.wait();
        Err(format!("zaun-host run wrote no address in {secs} s"))
    }

    pub fn pid(&self) -> Option<u32> {
        self.child.as_ref().map(Child::id)
    }

    pub fn running(&mut self) -> bool {
        match &mut self.child {
            Some(c) => c.try_wait().ok().flatten().is_none(),
            None => false,
        }
    }

    /// Whether the process exited by itself (not stopped by the soak): its status.
    pub fn exited(&mut self) -> Option<String> {
        let c = self.child.as_mut()?;
        let status = c.try_wait().ok().flatten()?;
        self.child = None;
        Some(status.to_string())
    }

    /// Stops the process and waits for it to exit.
    pub fn stop(&mut self, how: Stop) {
        let Some(mut child) = self.child.take() else {
            return;
        };
        match how {
            Stop::Kill => {
                let _ = child.kill();
            }
            Stop::Term => {
                let _ = Command::new("kill")
                    .args(["-TERM", &child.id().to_string()])
                    .status();
                let t0 = now_ms();
                while now_ms() < t0 + 15_000 {
                    if child.try_wait().ok().flatten().is_some() {
                        break;
                    }
                    sleep_ms(50);
                }
                let _ = child.kill();
            }
        }
        let _ = child.wait();
    }

    /// `zaun-host bot <args…> --config …` (`--yes` added for install): the JSON answer.
    pub fn bot(&self, args: &[&str]) -> Result<Value, String> {
        let mut all = vec!["bot"];
        all.extend_from_slice(args);
        let config = self.config.to_str().unwrap();
        all.extend(["--config", config]);
        let out = cli(&self.exe, &all)?;
        // Install prints a few lines first; the answer is the JSON object at the end.
        let start = out
            .find("\n{")
            .map_or_else(|| out.find('{'), |i| Some(i + 1));
        let json = start.map_or("", |i| &out[i..]);
        serde_json::from_str(json).map_err(|e| format!("bot {args:?}: {e}: {out}"))
    }

    /// `(rss_kib, threads, fds)` of the running process.
    pub fn resources(&self) -> Option<(u64, u64, u64)> {
        let pid = self.pid()?;
        let status = std::fs::read_to_string(format!("/proc/{pid}/status")).ok()?;
        let field = |name: &str| {
            status
                .lines()
                .find_map(|l| l.strip_prefix(name))
                .and_then(|v| v.split_whitespace().next())
                .and_then(|v| v.parse::<u64>().ok())
        };
        let fds = std::fs::read_dir(format!("/proc/{pid}/fd")).ok()?.count() as u64;
        Some((field("VmRSS:")?, field("Threads:")?, fds))
    }
}

impl Drop for HostCtl {
    fn drop(&mut self) {
        self.stop(Stop::Kill);
    }
}
