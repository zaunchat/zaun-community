//! Invariant results and the report: `summary.md` (for people and the issue), `results.json`
//! (for trends), written as the run goes so a crash of the soak keeps what it found.

use std::collections::BTreeMap;
use std::io::Write as _;
use std::path::Path;

use serde_json::{Value, json};

use super::util::quantile;

/// Every invariant the soak checks, with what it means (the report lists them all, so a pass
/// says what was checked).
pub const INVARIANTS: &[(&str, &str)] = &[
    (
        "delivery.lost",
        "every answered message reaches every member who can see it",
    ),
    (
        "delivery.duplicate",
        "one send makes one message (no second message id for a send)",
    ),
    (
        "delivery.order",
        "each member applies a channel's events in channel_seq order",
    ),
    (
        "delivery.gapless",
        "by the end, each member holds every channel_seq of every channel (no hole left)",
    ),
    (
        "delivery.history",
        "each member's history holds every kept message once, none deleted",
    ),
    (
        "delete.unexpected",
        "no message is deleted except by the soak (or a bot, by its rules)",
    ),
    (
        "edit.applied",
        "the last edit of a message is what everyone holds",
    ),
    (
        "bot.replay",
        "a hosted bot gets each event at most once (the recorder's counts)",
    ),
    (
        "bot.missed",
        "a hosted bot gets every message posted while it runs",
    ),
    (
        "bot.online",
        "every running hosted bot shows online, also after restarts",
    ),
    (
        "bot.health",
        "no bot is disabled after repeated crashes or stops running",
    ),
    (
        "counting.kept",
        "the Counting bot deletes wrong numbers only, never a counted one",
    ),
    (
        "welcome.once",
        "the Welcome bot greets each joining member exactly once",
    ),
    (
        "giveaway.ends",
        "a giveaway ends exactly once, on time, also across restarts",
    ),
    (
        "tickets.once",
        "each ticket opened makes exactly one channel, and closes",
    ),
    (
        "recover.ready",
        "every client is ready again (verified welcome) soon after a disruption",
    ),
    (
        "request.stuck",
        "no command stays unanswered while the host is up",
    ),
    (
        "attachment.verify",
        "attachments upload, and download with the same bytes",
    ),
    (
        "host.up",
        "the host starts every time, and never exits by itself",
    ),
    (
        "host.logs",
        "no panic, crash-disable, watchdog failure or unrecovered gap in host logs",
    ),
    (
        "host.resources",
        "host memory, threads and file descriptors stay bounded",
    ),
    (
        "update.outcome",
        "a self-update from the previous stable comes up healthy, no rollback",
    ),
    (
        "latency.budget",
        "message.send latency (outside disruptions) within its budget",
    ),
    (
        "soak.harness",
        "the soak itself ran its steps (setup, bots, final checks)",
    ),
];

#[derive(Default)]
pub(super) struct Inv {
    checks: u64,
    failures: Vec<String>,
}

/// What the invariants found.
#[derive(Default)]
pub struct Findings {
    pub(super) invs: BTreeMap<String, Inv>,
    /// When the run started (failures say how far into it they were found).
    pub start_ms: u64,
    /// Timeline of what the soak did (chaos, phases), for the report.
    pub timeline: Vec<(f64, String)>,
    pub notes: Vec<String>,
    pub stats: BTreeMap<String, Value>,
}

/// Failures kept per invariant in the report (all are counted).
const KEEP: usize = 25;

impl Findings {
    /// One check of `inv` passed.
    pub fn pass(&mut self, inv: &str) {
        self.invs.entry(inv.to_owned()).or_default().checks += 1;
    }

    pub fn passes(&mut self, inv: &str, n: u64) {
        self.invs.entry(inv.to_owned()).or_default().checks += n;
    }

    /// One check of `inv` failed.
    pub fn fail(&mut self, inv: &str, why: impl Into<String>) {
        let t = super::util::now_ms().saturating_sub(self.start_ms) / 1000;
        let why = format!("[{t} s] {}", why.into());
        eprintln!("[soak] FAIL {inv}: {why}");
        let e = self.invs.entry(inv.to_owned()).or_default();
        e.checks += 1;
        e.failures.push(why);
    }

    pub fn check(&mut self, inv: &str, ok: bool, why: impl FnOnce() -> String) {
        if ok {
            self.pass(inv);
        } else {
            self.fail(inv, why());
        }
    }

    pub fn failed(&self) -> bool {
        self.invs.values().any(|i| !i.failures.is_empty())
    }

    pub fn failures(&self, inv: &str) -> usize {
        self.invs.get(inv).map_or(0, |i| i.failures.len())
    }

    pub fn stat(&mut self, key: &str, v: Value) {
        self.stats.insert(key.to_owned(), v);
    }

    /// Writes `summary.md` and `results.json` into `out`.
    pub fn write(&self, out: &Path, head: &str, latency: &BTreeMap<String, Vec<(u64, bool)>>) {
        let mut md = String::new();
        let verdict = if self.failed() { "FAILED" } else { "passed" };
        md.push_str(&format!("# Zaun soak: {verdict}\n\n{head}\n\n"));
        md.push_str("## Invariants\n\n| invariant | checks | failures | what it means |\n|---|---:|---:|---|\n");
        let mut results = Vec::new();
        for (name, what) in INVARIANTS {
            let inv = self.invs.get(*name);
            let (checks, fails) = inv.map_or((0, 0), |i| (i.checks, i.failures.len()));
            let mark = if fails > 0 {
                "**FAIL**"
            } else if checks == 0 {
                "not run"
            } else {
                "ok"
            };
            md.push_str(&format!(
                "| `{name}` {mark} | {checks} | {fails} | {what} |\n"
            ));
            results.push(json!({
                "invariant": name, "checks": checks, "failures": fails,
                "examples": inv.map(|i| i.failures.iter().take(KEEP).cloned().collect::<Vec<_>>()).unwrap_or_default(),
            }));
        }
        for (name, inv) in &self.invs {
            if !INVARIANTS.iter().any(|(n, _)| n == name) {
                md.push_str(&format!(
                    "| `{name}` | {} | {} | (unlisted) |\n",
                    inv.checks,
                    inv.failures.len()
                ));
            }
        }
        if self.failed() {
            md.push_str("\n## Failures\n\n");
            for (name, inv) in &self.invs {
                if inv.failures.is_empty() {
                    continue;
                }
                md.push_str(&format!(
                    "### `{name}` ({} failures)\n\n",
                    inv.failures.len()
                ));
                for f in inv.failures.iter().take(KEEP) {
                    md.push_str(&format!("- {}\n", f.replace('\n', " ")));
                }
                if inv.failures.len() > KEEP {
                    md.push_str(&format!("- … and {} more\n", inv.failures.len() - KEEP));
                }
                md.push('\n');
            }
        }
        md.push_str("\n## Latency (ms)\n\n| command | n | p50 | p95 | p99 | max | calm n | calm p50 | calm p95 | calm p99 |\n|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|\n");
        let mut lat = serde_json::Map::new();
        for (kind, samples) in latency {
            let mut all: Vec<u64> = samples.iter().map(|s| s.0).collect();
            let mut calm: Vec<u64> = samples.iter().filter(|s| s.1).map(|s| s.0).collect();
            let row = [
                all.len() as u64,
                quantile(&mut all, 0.5),
                quantile(&mut all, 0.95),
                quantile(&mut all, 0.99),
                all.last().copied().unwrap_or(0),
                calm.len() as u64,
                quantile(&mut calm, 0.5),
                quantile(&mut calm, 0.95),
                quantile(&mut calm, 0.99),
            ];
            md.push_str(&format!(
                "| {kind} | {} |\n",
                row.iter()
                    .map(u64::to_string)
                    .collect::<Vec<_>>()
                    .join(" | ")
            ));
            lat.insert(
                kind.clone(),
                json!({"n": row[0], "p50": row[1], "p95": row[2], "p99": row[3], "max": row[4],
                       "calm_n": row[5], "calm_p50": row[6], "calm_p95": row[7], "calm_p99": row[8]}),
            );
        }
        md.push_str("\n## Stats\n\n");
        for (k, v) in &self.stats {
            md.push_str(&format!("- {k}: {v}\n"));
        }
        md.push_str("\n## Timeline\n\n");
        for (t, what) in &self.timeline {
            md.push_str(&format!("- {t:.0} s: {what}\n"));
        }
        if !self.notes.is_empty() {
            md.push_str("\n## Notes\n\n");
            for n in &self.notes {
                md.push_str(&format!("- {n}\n"));
            }
        }
        std::fs::write(out.join("summary.md"), md).unwrap();
        let results = json!({
            "passed": !self.failed(),
            "head": head,
            "invariants": results,
            "latency": lat,
            "stats": self.stats,
            "timeline": self.timeline.iter().map(|(t, w)| json!([t, w])).collect::<Vec<_>>(),
            "notes": self.notes,
        });
        let mut f = std::fs::File::create(out.join("results.json")).unwrap();
        let _ = writeln!(f, "{}", serde_json::to_string_pretty(&results).unwrap());
    }
}
