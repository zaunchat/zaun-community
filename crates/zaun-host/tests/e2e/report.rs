//! The run's measurements, printed and appended to `<run>/report.txt` as they come, so a
//! failed run keeps what it measured.

use std::io::Write as _;
use std::path::{Path, PathBuf};

/// Where the run writes its findings.
pub struct Report {
    path: PathBuf,
}

impl Report {
    /// A report in `dir/report.txt`.
    pub fn new(dir: &Path) -> Self {
        Self {
            path: dir.join("report.txt"),
        }
    }

    /// Prints and records one line.
    pub fn line(&self, text: impl AsRef<str>) {
        let text = text.as_ref();
        eprintln!("[live-e2e] {text}");
        let mut f = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&self.path)
            .unwrap();
        writeln!(f, "{text}").unwrap();
    }
}

/// Files under `dir` (one level) whose name ends with `suffix`.
pub fn files(dir: &Path, suffix: &str) -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = std::fs::read_dir(dir)
        .unwrap()
        .filter_map(Result::ok)
        .map(|e| e.path())
        .filter(|p| p.to_string_lossy().ends_with(suffix))
        .collect();
    out.sort();
    out
}

/// Public preset relay hosts `simplex-client` knows (`engine/presets.rs`).
const PRESET_HOSTS: [&str; 3] = ["simplex.im", "simplexonflux.com", ".onion"];

/// Fails when any log under `dir` names a preset relay; returns the logs checked.
pub fn assert_no_presets(dir: &Path) -> usize {
    let logs: Vec<PathBuf> = files(dir, ".log");
    for log in &logs {
        let text = std::fs::read_to_string(log).unwrap_or_default();
        for host in PRESET_HOSTS {
            assert!(!text.contains(host), "{} names {host}", log.display());
        }
    }
    logs.len()
}

/// `(min, median, max)` of `values`, in ms.
pub fn spread(values: &[u64]) -> String {
    let mut v = values.to_vec();
    v.sort_unstable();
    match v.as_slice() {
        [] => "n/a".to_owned(),
        s => format!(
            "min {} / median {} / max {} ms",
            s[0],
            s[s.len() / 2],
            s[s.len() - 1]
        ),
    }
}
