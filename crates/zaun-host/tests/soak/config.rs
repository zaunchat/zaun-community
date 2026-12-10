//! The run's settings, from the environment (`scripts/soak/run.sh` sets them).

use std::path::PathBuf;

use super::util::now_ms;

/// What a run does and against what.
#[derive(Debug, Clone)]
pub struct Config {
    /// `quick` or `nightly` (names the schedule's density).
    pub mode: String,
    /// How long the workload runs (after setup), in seconds.
    pub secs: u64,
    pub seed: u64,
    /// Long-lived clients, the owner included.
    pub clients: usize,
    /// The local smp-server (`smp://FP@127.0.0.1:PORT`).
    pub smp: String,
    /// The local xftp-server and its files directory: attachments on when set.
    pub xftp: Option<String>,
    /// `scripts/local-smp/smp-server.sh` (with its environment inherited), to restart the relay.
    pub smp_script: Option<PathBuf>,
    /// The host binary under test.
    pub host_bin: PathBuf,
    /// The previous stable release's binary and its version: the run starts on it and
    /// updates to `host_bin` (the self-update scenario).
    pub from: Option<(PathBuf, String)>,
    /// A directory of official bot packages (`<app_id>.zbot`) and `catalog.json`.
    pub bots_dir: Option<PathBuf>,
    /// The recorder bot's component (`zaun_soak_recorder.wasm`).
    pub recorder: Option<PathBuf>,
    /// Where the report and every log go.
    pub out: PathBuf,
    /// Force ratchet desyncs (a member's store rolled back) and require recovery.
    pub desync: bool,
    /// Seconds a client may take to be ready (verified welcome) again after a disruption.
    pub recover_secs: u64,
    /// Seconds a command may stay unanswered while the host is up before it counts as stuck.
    pub stuck_secs: u64,
    /// Workload actions per second, across every client.
    pub rate: f64,
    /// Latency budgets for `message.send` outside disruptions (ms): p50, p95, p99.
    pub budget_ms: [u64; 3],
}

fn var(name: &str) -> Option<String> {
    std::env::var(name).ok().filter(|v| !v.trim().is_empty())
}

fn num<T: std::str::FromStr>(name: &str, default: T) -> T {
    var(name)
        .and_then(|v| v.trim().parse().ok())
        .unwrap_or(default)
}

impl Config {
    /// From `ZAUN_SOAK_*` and `ZAUN_LIVE_SMP`/`ZAUN_LIVE_XFTP`; `None` without a relay.
    pub fn from_env() -> Option<Self> {
        let smp = var("ZAUN_LIVE_SMP")?;
        let host = smp.rsplit_once('@').map(|(_, h)| h).unwrap_or_default();
        assert!(
            host.starts_with("127.0.0.1:"),
            "the soak only runs against a local smp-server, got {host}"
        );
        let mode = var("ZAUN_SOAK_MODE").unwrap_or_else(|| "quick".into());
        let default_minutes = if mode == "nightly" { 90.0 } else { 8.0 };
        let minutes: f64 = num("ZAUN_SOAK_MINUTES", default_minutes);
        let out =
            var("ZAUN_SOAK_OUT").map_or_else(|| crate::e2e::run_dir().join("soak"), PathBuf::from);
        std::fs::create_dir_all(&out).unwrap();
        // The host's control socket (<out>/host/.control-<16 hex>/sock) must fit sun_path.
        let sock = out.join("host/.control-0123456789abcdef/sock");
        assert!(
            sock.as_os_str().len() < 108,
            "ZAUN_SOAK_OUT is too long for the host's control socket ({}); pick a shorter path",
            sock.display()
        );
        let host_bin = var("ZAUN_SOAK_HOST_BIN").map_or_else(
            || PathBuf::from(env!("CARGO_BIN_EXE_zaun-host")),
            PathBuf::from,
        );
        let from = match (var("ZAUN_SOAK_FROM_BIN"), var("ZAUN_SOAK_FROM_VERSION")) {
            (Some(b), Some(v)) => Some((PathBuf::from(b), v)),
            _ => None,
        };
        Some(Self {
            mode,
            secs: (minutes * 60.0) as u64,
            seed: num("ZAUN_SOAK_SEED", now_ms() % 1_000_000),
            clients: num("ZAUN_SOAK_CLIENTS", 6usize).max(3),
            smp,
            xftp: var("ZAUN_LIVE_XFTP"),
            smp_script: var("ZAUN_SOAK_SMP_SCRIPT").map(PathBuf::from),
            host_bin,
            from,
            bots_dir: var("ZAUN_SOAK_BOTS").map(PathBuf::from),
            recorder: var("ZAUN_SOAK_RECORDER").map(PathBuf::from),
            out,
            desync: var("ZAUN_SOAK_DESYNC").is_some_and(|v| v == "1"),
            recover_secs: num("ZAUN_SOAK_RECOVER_SECS", 150),
            stuck_secs: num("ZAUN_SOAK_STUCK_SECS", 240),
            rate: num("ZAUN_SOAK_RATE", 1.5),
            budget_ms: [
                num("ZAUN_SOAK_P50_MS", 3_000),
                num("ZAUN_SOAK_P95_MS", 10_000),
                num("ZAUN_SOAK_P99_MS", 30_000),
            ],
        })
    }
}
