//! The markdown table the benchmark prints, and number formatting.

use crate::measure::process;
use crate::measure::stats::Samples;
use crate::simulation::harness::Sim;

/// Rows of `| phase | metric | value |`.
#[derive(Debug, Default)]
pub struct Report {
    rows: Vec<(String, String, String)>,
}

impl Report {
    /// Adds a row.
    pub fn row(&mut self, phase: &str, metric: &str, value: impl Into<String>) {
        if self.rows.last().is_none_or(|(p, _, _)| p != phase) {
            // Progress for long runs; the table itself goes to stdout at the end.
            eprintln!("zaun-bench: {phase}");
        }
        self.rows
            .push((phase.to_owned(), metric.to_owned(), value.into()));
    }

    /// Adds a p50 / p95 / p99 / max row for `s`.
    pub fn latency95(&mut self, phase: &str, what: &str, s: &Samples) {
        self.row(
            phase,
            &format!("{what}: calls / p50 / p95 / p99 / max"),
            format!(
                "{} / {} / {} / {} / {}",
                s.count(),
                us(s.quantile(0.50)),
                us(s.quantile(0.95)),
                us(s.quantile(0.99)),
                us(s.quantile(1.0))
            ),
        );
    }

    /// Adds p50 / p99 / mean rows for `s`.
    pub fn latency(&mut self, phase: &str, what: &str, s: &Samples) {
        let mean = s.total_ns().checked_div(s.count()).unwrap_or(0);
        self.row(
            phase,
            &format!("{what}: calls / p50 / p99 / mean"),
            format!(
                "{} / {} / {} / {}",
                s.count(),
                us(s.quantile(0.50)),
                us(s.quantile(0.99)),
                us(mean)
            ),
        );
    }

    /// Adds the memory and database rows at the end of a phase.
    pub fn resources(&mut self, phase: &str, sim: &Sim) {
        let u = process::usage();
        self.row(phase, "peak RSS so far (VmHWM)", mib(u.hwm_kib * 1024));
        self.row(phase, "RSS now (VmRSS)", mib(u.rss_kib * 1024));
        let (db, wal) = process::db_size(&sim.db_path);
        self.row(
            phase,
            "host.db / -wal size",
            format!("{} / {}", mib(db), mib(wal)),
        );
    }

    /// The table.
    #[must_use]
    pub fn markdown(&self) -> String {
        let mut out = String::from("| phase | metric | value |\n|---|---|---|\n");
        for (p, m, v) in &self.rows {
            out.push_str(&format!("| {p} | {m} | {v} |\n"));
        }
        out
    }
}

/// `ns` as microseconds.
#[must_use]
pub fn us(ns: u64) -> String {
    #[allow(clippy::cast_precision_loss)]
    let v = ns as f64 / 1_000.0;
    format!("{v:.1} µs")
}

/// `ns` as seconds.
#[must_use]
pub fn secs(ns: u64) -> String {
    #[allow(clippy::cast_precision_loss)]
    let v = ns as f64 / 1e9;
    format!("{v:.2} s")
}

/// Bytes as KiB.
#[must_use]
pub fn kib(bytes: u64) -> String {
    #[allow(clippy::cast_precision_loss)]
    let v = bytes as f64 / 1024.0;
    format!("{v:.1} KiB")
}

/// Bytes as MiB.
#[must_use]
pub fn mib(bytes: u64) -> String {
    #[allow(clippy::cast_precision_loss)]
    let v = bytes as f64 / (1024.0 * 1024.0);
    format!("{v:.1} MiB")
}

/// `a / b` with one decimal.
#[must_use]
pub fn per(a: u64, b: u64) -> String {
    if b == 0 {
        return "n/a".to_owned();
    }
    #[allow(clippy::cast_precision_loss)]
    let v = a as f64 / b as f64;
    format!("{v:.1}")
}
