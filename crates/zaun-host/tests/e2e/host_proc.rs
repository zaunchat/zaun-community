//! The `zaun-host` daemon as a real child process: `init`, `id`, `run`, kill, run again.

use std::fs::OpenOptions;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};

use zaun_community_protocol::b64;
use zaun_community_protocol::ids::CommunityId;
use zaun_community_protocol::keys::PublicKey;

use super::{now_ms, pause};

/// One host data directory and, while it runs, its process.
pub struct HostProc {
    bin: PathBuf,
    pub dir: PathBuf,
    config: PathBuf,
    child: Option<Child>,
    /// How many times `run` was started (names the log files).
    pub starts: u32,
}

fn cli(bin: &Path, args: &[&str]) -> String {
    let out = Command::new(bin)
        .args(args)
        .env_remove("ZAUN_HOST_PASSPHRASE")
        .output()
        .expect("zaun-host runs");
    let text = String::from_utf8_lossy(&out.stdout).into_owned();
    assert!(
        out.status.success(),
        "zaun-host {args:?} failed: {text}{}",
        String::from_utf8_lossy(&out.stderr)
    );
    text
}

impl HostProc {
    /// `zaun-host init` on `smp` only; creation allow-listed to `allow`; debug logging.
    pub fn init(dir: &Path, smp: &str, allow: CommunityId) -> Self {
        Self::init_with(dir, smp, None, allow)
    }

    /// [`HostProc::init`], with `xftp` as the file server when given (attachments on).
    pub fn init_with(dir: &Path, smp: &str, xftp: Option<&str>, allow: CommunityId) -> Self {
        let bin = PathBuf::from(env!("CARGO_BIN_EXE_zaun-host"));
        let d = dir.to_str().unwrap();
        let mut args = vec!["init", "--data-dir", d, "--smp", smp];
        if let Some(x) = xftp {
            args.extend(["--xftp", x]);
        }
        cli(&bin, &args);
        let config = dir.join("zaun-host.toml");
        let text = std::fs::read_to_string(&config).unwrap();
        let edited = text
            .replace(
                "community_creation = \"closed\"",
                "community_creation = \"allow_list\"",
            )
            .replace(
                "creation_allow_list = []",
                &format!("creation_allow_list = [\"{}\"]", allow.to_b64()),
            )
            .replace("log_level = \"info\"", "log_level = \"debug\"");
        assert_ne!(text, edited, "the rendered config changed shape");
        std::fs::write(&config, edited).unwrap();
        Self {
            bin,
            dir: dir.to_owned(),
            config,
            child: None,
            starts: 0,
        }
    }

    /// `zaun-host id`: the host id (base64url) and the public key.
    pub fn id(&self) -> (String, PublicKey) {
        let out = cli(
            &self.bin,
            &["id", "--config", self.config.to_str().unwrap()],
        );
        let field = |name: &str| {
            out.lines()
                .find_map(|l| l.strip_prefix(name))
                .map(|v| v.trim().to_owned())
                .unwrap_or_else(|| panic!("no {name} in {out}"))
        };
        let key = b64::decode(&field("public_key:")).unwrap();
        (field("host_id:"), PublicKey::from_bytes(&key).unwrap())
    }

    /// The log file of start number `n`.
    pub fn log_path(&self, n: u32) -> PathBuf {
        self.dir.with_file_name(format!("host-run-{n}.log"))
    }

    /// Starts `zaun-host run` and waits until it has written its address (≤ 90 s).
    /// Returns the address and the milliseconds the start took.
    pub fn start(&mut self) -> (String, u64) {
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
        let mut child = Command::new(&self.bin)
            .args(["run", "--config", self.config.to_str().unwrap()])
            .env_remove("ZAUN_HOST_PASSPHRASE")
            .stdout(Stdio::from(log.try_clone().unwrap()))
            .stderr(Stdio::from(log))
            .spawn()
            .unwrap();
        while now_ms() < t0 + 90_000 {
            if let Some(status) = child.try_wait().unwrap() {
                panic!("zaun-host run exited early: {status}");
            }
            if let Ok(text) = std::fs::read_to_string(&address_file)
                && text.ends_with('\n')
            {
                self.child = Some(child);
                return (text.trim().to_owned(), now_ms() - t0);
            }
            pause();
        }
        let _ = child.kill();
        let _ = child.wait();
        panic!("zaun-host run wrote no address in 90 s");
    }

    /// The running process id.
    pub fn pid(&self) -> Option<u32> {
        self.child.as_ref().map(Child::id)
    }

    /// Kills the process (SIGKILL, as `run` has no signal handler: crash-safe by design).
    pub fn kill(&mut self) {
        if let Some(mut child) = self.child.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

impl Drop for HostProc {
    fn drop(&mut self) {
        self.kill();
    }
}
