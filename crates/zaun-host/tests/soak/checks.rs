//! The invariants: checked as the run goes (recovery, stuck commands, resources, host logs, bots)
//! and once at the end (delivery, history, bots' records, giveaways, welcomes, latency, leaks).

use std::collections::HashMap;

use serde_json::{Value, json};

use super::member::Tag;
use super::util::{now_ms, quantile};
use super::world::World;

/// The systemd unit's `TasksMax` (deploy/zaun-host.service): the host's threads must stay well
/// under it.
fn tasks_max() -> u64 {
    let unit =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../deploy/zaun-host.service");
    std::fs::read_to_string(unit)
        .ok()
        .and_then(|t| {
            t.lines()
                .find_map(|l| l.trim().strip_prefix("TasksMax="))
                .and_then(|v| v.trim().parse().ok())
        })
        .unwrap_or(512)
}

/// Log lines that fail the run: (needle, invariant, what it means).
const BAD_LINES: &[(&str, &str, &str)] = &[
    ("panicked at", "host.logs", "a panic"),
    (
        "disabled after repeated crashes",
        "bot.health",
        "a bot disabled after repeated crashes",
    ),
    (
        "could not start the watchdog thread",
        "host.logs",
        "a bot's watchdog thread did not start",
    ),
];

impl World {
    /// Checks due while the run goes; `tick` counts seconds.
    pub fn periodic(&mut self, tick: u64) {
        let now = now_ms();
        if self.host_up
            && let Some(status) = self.host.exited()
        {
            self.f.fail(
                "host.up",
                format!(
                    "the host exited by itself ({status}); see host-{}.log",
                    self.host.starts
                ),
            );
            self.check_logs();
            self.host_up = false;
            self.start_host("after it exited by itself");
            self.disrupted("unplanned host exit", true);
        }
        let recover_ms = self.cfg.recover_secs * 1000;
        for r in 0..self.recoveries.len() {
            let rec = self.recoveries[r].clone();
            if rec.checked || now < rec.until + recover_ms {
                continue;
            }
            self.recoveries[r].checked = true;
            for i in 0..self.members.len() {
                let m = &self.members[i];
                if !m.core || !m.online || rec.only.is_some_and(|o| o != i) {
                    continue;
                }
                // Asleep or cut off since: that later disruption's own check covers it.
                if m.unready_since.is_some_and(|u| u > rec.until + 1_000) {
                    continue;
                }
                let welcomed = !rec.rehello || m.welcomes.iter().any(|&w| w >= rec.until);
                let ok = m.ready() && welcomed;
                let (name, state) = (m.name, m.state());
                self.f.check("recover.ready", ok, || {
                    format!(
                        "{name} not ready {} s after \"{}\" (state {state}, new welcome {welcomed})",
                        self.cfg.recover_secs, rec.what
                    )
                });
            }
        }
        // Stuck: a command unanswered for long while the host has been up all that time.
        let stuck_ms = self.cfg.stuck_secs * 1000;
        if self.host_up && now > self.host.started_ms + stuck_ms {
            let mut found = Vec::new();
            for m in &self.members {
                if !m.online {
                    continue;
                }
                for p in m.pending.values() {
                    if now > p.at + stuck_ms && p.at > self.host.started_ms {
                        found.push((m.idx, m.name, p.kind, p.at));
                    }
                }
            }
            if found.is_empty() {
                self.f.pass("request.stuck");
            }
            for (i, name, kind, at) in found {
                if self.stuck_reported.insert((i, at)) {
                    let state = self.members[i].state();
                    self.f.fail(
                        "request.stuck",
                        format!(
                            "{name}: {kind} unanswered for {} s with the host up (session {state})",
                            (now - at) / 1000
                        ),
                    );
                }
            }
        }
        if tick.is_multiple_of(10) {
            self.sample();
        }
        if tick.is_multiple_of(30) {
            self.check_logs();
        }
        if tick % 90 == 45 && self.calm() && self.host_up && now > self.host.started_ms + 60_000 {
            self.check_bots();
        }
    }

    /// One resource sample, with the absolute bounds.
    fn sample(&mut self) {
        let Some((rss, threads, fds)) = self.host.resources() else {
            return;
        };
        self.resources
            .push((now_ms(), self.host.starts, rss, threads, fds));
        let cap = tasks_max() / 2;
        self.f.check("host.resources", threads <= cap, || {
            format!(
                "the host runs {threads} threads, over half the unit's TasksMax ({cap} of {})",
                tasks_max()
            )
        });
        self.f.check("host.resources", fds <= 768, || {
            format!("the host holds {fds} file descriptors")
        });
        self.f.check("host.resources", rss <= 1_536 * 1024, || {
            format!("the host's RSS is {} MiB", rss / 1024)
        });
    }

    /// Scans the host logs (every start's, from where the last scan stopped).
    pub fn check_logs(&mut self) {
        thread_local! {
            static READ: std::cell::RefCell<HashMap<std::path::PathBuf, usize>> = Default::default();
        }
        for path in self.host.log_paths() {
            let Ok(text) = std::fs::read_to_string(&path) else {
                continue;
            };
            let from = READ.with(|r| r.borrow().get(&path).copied().unwrap_or(0));
            if text.len() <= from {
                continue;
            }
            let new = &text[from..];
            READ.with(|r| r.borrow_mut().insert(path.clone(), text.len()));
            let file = path.file_name().unwrap().to_string_lossy().into_owned();
            self.f.pass("host.logs");
            for line in new.lines() {
                for (needle, inv, what) in BAD_LINES {
                    if line.contains(needle) {
                        self.f.fail(
                            inv,
                            format!(
                                "{what} in {file}: {}",
                                line.chars().take(400).collect::<String>()
                            ),
                        );
                    }
                }
                if line.contains("event stream gap") {
                    *self
                        .errors
                        .entry("host log: bot event stream gap".into())
                        .or_default() += 1;
                }
                if line.starts_with("zaun-host error:") {
                    *self
                        .errors
                        .entry("host log: error lines".into())
                        .or_default() += 1;
                }
            }
        }
    }

    /// Wakes every core client and waits until all are ready and nothing is in flight.
    pub fn settle(&mut self) {
        self.event("settling: every client awake, nothing in flight");
        for i in 0..self.members.len() {
            if self.members[i].core {
                self.members[i].wake();
                self.members[i].peer.skew_ms = 0;
            }
        }
        let ok = self.wait_until(300, |w| {
            w.members
                .iter()
                .filter(|m| m.core)
                .all(|m| m.ready() && m.pending.is_empty())
                && w.jobs.iter().all(|j| {
                    !matches!(
                        j,
                        super::jobs::Job::Attachment {
                            stage: super::jobs::Stage::Declared
                                | super::jobs::Stage::Sending(_)
                                | super::jobs::Stage::Posting(..),
                            ..
                        }
                    )
                })
        });
        if !ok {
            for m in &self.members {
                if m.core && (!m.ready() || !m.pending.is_empty()) {
                    let kinds: Vec<&str> = m.pending.values().map(|p| p.kind).collect();
                    let (name, state) = (m.name, m.state());
                    self.f.fail(
                        "recover.ready",
                        format!(
                            "{name} did not settle in 300 s (session {state}, in flight {kinds:?})"
                        ),
                    );
                }
            }
        }
        // Events still on their way.
        self.idle(20_000);
    }

    /// Every invariant that needs the whole run.
    pub fn final_checks(&mut self) {
        self.settle();
        self.check_bots();
        self.final_delivery();
        self.final_history();
        self.final_counting();
        self.final_welcomes();
        self.final_giveaways();
        self.final_tickets();
        self.check_logs();
        self.final_resources();
        self.final_latency();
    }

    fn final_delivery(&mut self) {
        // One send, one message.
        let dups: Vec<(String, usize)> = self
            .ledger
            .ids_of_content
            .iter()
            .filter(|(c, ids)| {
                ids.len() > 1
                    && !c.is_empty()
                    && !self.ledger.msgs[self.ledger.by_content[*c]].counting
            })
            .map(|(c, ids)| (c.clone(), ids.len()))
            .collect();
        for (c, n) in &dups {
            self.f.fail(
                "delivery.duplicate",
                format!("{c:?} was created as {n} messages"),
            );
        }
        let sends = self.ledger.msgs.iter().filter(|m| m.id.is_some()).count() as u64;
        self.f.passes(
            "delivery.duplicate",
            sends.saturating_sub(dups.len() as u64),
        );
        // Every kept message reached every core client (live or caught up).
        let core: Vec<usize> = (0..self.members.len())
            .filter(|&i| self.members[i].core)
            .collect();
        let mut lost: HashMap<usize, Vec<String>> = HashMap::new();
        let mut ok = 0u64;
        for m in self.ledger.kept() {
            let id = m.id.clone().unwrap();
            for &i in &core {
                if i == m.author {
                    continue;
                }
                if self.ledger.seen.contains_key(&(i, id.clone())) {
                    ok += 1;
                } else {
                    let at = m.sent_at.saturating_sub(self.log_start()) / 1000;
                    lost.entry(i)
                        .or_default()
                        .push(format!("{id} ({:?}, {at} s)", m.content));
                }
            }
        }
        self.f.passes("delivery.lost", ok);
        for (i, l) in lost {
            let name = self.members[i].name;
            self.f.fail(
                "delivery.lost",
                format!(
                    "{name} never got {} message(s): {}",
                    l.len(),
                    l.iter().take(8).cloned().collect::<Vec<_>>().join(", ")
                ),
            );
        }
        // No hole left in any member's channel streams.
        let mut holes = Vec::new();
        for ((i, ch), seen) in &self.ledger.seqs_seen {
            if !self.members[*i].core || seen.is_empty() {
                continue;
            }
            let (lo, hi) = (*seen.iter().min().unwrap(), *seen.iter().max().unwrap());
            let missing: Vec<u64> = (lo..=hi).filter(|s| !seen.contains(s)).collect();
            holes.push((self.members[*i].name, ch.clone(), lo, hi, missing));
        }
        for (name, ch, lo, hi, missing) in holes {
            self.f.check("delivery.gapless", missing.is_empty(), || {
                format!(
                    "{name}: channel {ch} seq {lo}..={hi} misses {} seq(s): {:?}",
                    missing.len(),
                    missing.iter().take(12).collect::<Vec<_>>()
                )
            });
        }
        self.f.stat(
            "events redelivered to clients (same message id again; idempotent)",
            json!(self.ledger.redelivered),
        );
    }

    /// Reads a channel's whole history as client `i`: (message id → (content, count)).
    fn history(&mut self, i: usize, channel: &str) -> Option<HashMap<String, (String, u32)>> {
        let mut out: HashMap<String, (String, u32)> = HashMap::new();
        let mut before: Option<u64> = None;
        for _ in 0..500 {
            let mut body = json!({"limit": 100});
            if let Some(b) = before {
                body["before"] = json!(b);
            }
            let page = match self.call(i, "message.history", body, Some(channel), 120) {
                Ok(p) => p,
                Err(e) => {
                    self.f.fail(
                        "delivery.history",
                        format!("{}: message.history: {e}", self.members[i].name),
                    );
                    return None;
                }
            };
            let msgs = page["messages"].as_array().cloned().unwrap_or_default();
            for m in &msgs {
                let id = m["message_id"].as_str().unwrap_or_default().to_owned();
                let content = m["content"].as_str().unwrap_or_default().to_owned();
                out.entry(id).or_insert((content, 0)).1 += 1;
            }
            let low = msgs.iter().filter_map(|m| m["sequence"].as_u64()).min();
            if !page["has_more"].as_bool().unwrap_or(false) || low.is_none() {
                break;
            }
            before = low;
        }
        Some(out)
    }

    fn final_history(&mut self) {
        let readers = [0, 1];
        let chans: Vec<String> = self
            .ledger
            .msgs
            .iter()
            .map(|m| m.channel.clone())
            .collect::<std::collections::BTreeSet<_>>()
            .into_iter()
            .collect();
        for &i in &readers {
            for ch in &chans {
                let Some(h) = self.history(i, ch) else {
                    continue;
                };
                let name = self.members[i].name;
                let msgs: Vec<_> = self
                    .ledger
                    .msgs
                    .iter()
                    .filter(|m| &m.channel == ch && m.id.is_some() && !m.refused)
                    .cloned()
                    .collect();
                for m in msgs {
                    let id = m.id.clone().unwrap();
                    let got = h.get(&id);
                    if m.deleted_by_test || m.expect_bot_delete {
                        self.f.check("delivery.history", got.is_none(), || {
                            format!(
                                "{name}: deleted message {id} ({:?}) is still in the history",
                                m.content
                            )
                        });
                        continue;
                    }
                    match got {
                        None => {
                            let by = self.ledger.deleted.get(&id).cloned();
                            self.f.fail("delivery.history", format!("{name}: {id} ({:?}) missing from the history (deleted by {by:?})", m.content));
                        }
                        Some((_, n)) if *n > 1 => self.f.fail(
                            "delivery.history",
                            format!("{name}: {id} appears {n} times in the history"),
                        ),
                        Some((content, _)) => {
                            self.f.pass("delivery.history");
                            if let Some(want) = &m.edited_to {
                                let same = content == want;
                                self.f.check("edit.applied", same, || {
                                    format!(
                                        "{name}: {id} reads {content:?}, last edit was {want:?}"
                                    )
                                });
                            }
                        }
                    }
                }
            }
        }
    }

    /// Every deliberate wrong number was deleted (by the bot).
    fn final_counting(&mut self) {
        if self.bots.counting.is_none() {
            return;
        }
        let wrong: Vec<_> = self
            .ledger
            .msgs
            .iter()
            .filter(|m| m.expect_bot_delete && m.id.is_some())
            .cloned()
            .collect();
        for m in wrong {
            let id = m.id.clone().unwrap();
            let gone = self.ledger.deleted.contains_key(&id);
            self.f.check("counting.kept", gone, || {
                format!(
                    "the wrong number {:?} ({id}) was never deleted by the Counting bot",
                    m.content
                )
            });
        }
        let counted = self
            .ledger
            .msgs
            .iter()
            .filter(|m| m.counting && !m.expect_bot_delete && m.id.is_some())
            .count();
        // Counted numbers still there (a deleted one already failed as it happened).
        let kept = self
            .ledger
            .msgs
            .iter()
            .filter(|m| {
                m.counting
                    && !m.expect_bot_delete
                    && m.id
                        .as_ref()
                        .is_some_and(|id| !self.ledger.deleted.contains_key(id))
            })
            .count();
        self.f.passes("counting.kept", kept as u64);
        self.f.stat("counting moves kept", json!(counted));
    }

    /// Per host start: memory, threads and descriptors must not keep growing.
    fn final_resources(&mut self) {
        let mut by_start: std::collections::BTreeMap<u32, Vec<(u64, u64, u64, u64)>> =
            Default::default();
        for &(t, s, rss, th, fds) in &self.resources {
            by_start.entry(s).or_default().push((t, rss, th, fds));
        }
        let mut summary = Vec::new();
        for (start, v) in by_start {
            if v.len() < 12 {
                continue;
            }
            // Past the first minute (startup, catch-up), first third against last third.
            let v: Vec<_> = v.into_iter().skip(6).collect();
            let third = v.len() / 3;
            let mut a: Vec<u64> = v[..third].iter().map(|x| x.1).collect();
            let mut b: Vec<u64> = v[v.len() - third..].iter().map(|x| x.1).collect();
            let (ra, rb) = (quantile(&mut a, 0.5), quantile(&mut b, 0.5));
            let ta = v[..third].iter().map(|x| x.2).max().unwrap_or(0);
            let tb = v[v.len() - third..].iter().map(|x| x.2).max().unwrap_or(0);
            let fa = v[..third].iter().map(|x| x.3).max().unwrap_or(0);
            let fb = v[v.len() - third..].iter().map(|x| x.3).max().unwrap_or(0);
            let mins = (v.last().unwrap().0 - v[0].0) / 60_000;
            summary.push(json!({"start": start, "minutes": mins, "rss_mib": [ra / 1024, rb / 1024], "threads": [ta, tb], "fds": [fa, fb]}));
            let grew = rb > ra + ra / 2 && rb > ra + 64 * 1024;
            self.f.check("host.resources", !grew, || {
                format!(
                    "start {start}: RSS grew {} → {} MiB over {mins} min",
                    ra / 1024,
                    rb / 1024
                )
            });
            self.f.check("host.resources", tb <= ta + 16, || {
                format!("start {start}: threads grew {ta} → {tb}")
            });
            self.f.check("host.resources", fb <= fa + 64, || {
                format!("start {start}: file descriptors grew {fa} → {fb}")
            });
        }
        let peak = |k: usize| {
            self.resources
                .iter()
                .map(|r| [r.2 / 1024, r.3, r.4][k])
                .max()
                .unwrap_or(0)
        };
        self.f.stat(
            "host resources per start (rss MiB, threads, fds: first third → last third)",
            json!(summary),
        );
        self.f.stat("host peak", json!({"rss_mib": peak(0), "threads": peak(1), "fds": peak(2), "tasks_max": tasks_max()}));
        let csv: String = self
            .resources
            .iter()
            .map(|(t, s, r, th, f)| format!("{},{s},{r},{th},{f}\n", t / 1000))
            .collect();
        let _ = std::fs::write(
            self.run.join("resources.csv"),
            format!("unix_s,start,rss_kib,threads,fds\n{csv}"),
        );
    }

    fn final_latency(&mut self) {
        let [b50, b95, b99] = self.cfg.budget_ms;
        let mut calm: Vec<u64> = self
            .ledger
            .latency
            .get("message.send")
            .map(|v| v.iter().filter(|s| s.1).map(|s| s.0).collect())
            .unwrap_or_default();
        let (p50, p95, p99) = (
            quantile(&mut calm, 0.5),
            quantile(&mut calm, 0.95),
            quantile(&mut calm, 0.99),
        );
        let n = calm.len();
        self.f.check("latency.budget", n >= 20, || {
            format!("only {n} calm message.send samples")
        });
        for (q, got, budget) in [("p50", p50, b50), ("p95", p95, b95), ("p99", p99, b99)] {
            self.f.check("latency.budget", got <= budget, || {
                format!("message.send {q} {got} ms over its {budget} ms budget ({n} calm samples)")
            });
        }
        let mut d: Vec<u64> = self
            .ledger
            .delivery
            .iter()
            .filter(|s| s.1)
            .map(|s| s.0)
            .collect();
        let (d50, d95, d99) = (
            quantile(&mut d, 0.5),
            quantile(&mut d, 0.95),
            quantile(&mut d, 0.99),
        );
        self.f.stat(
            "delivery send → other members (calm, ms)",
            json!({"n": d.len(), "p50": d50, "p95": d95, "p99": d99}),
        );
        let mut lat = self.ledger.latency.clone();
        lat.insert(
            "delivery (send → each other member)".into(),
            self.ledger.delivery.clone(),
        );
        self.ledger.latency = lat;
    }

    /// A probe command whose answer nobody waits for.
    #[allow(dead_code)]
    pub fn probe(&mut self, i: usize) {
        let t = self.ledger.token();
        let _ = self.members[i].send("presence.list", json!({}), None, Tag::Probe(t));
    }

    /// Error answers by command and code, for the report.
    pub fn error_stats(&mut self) {
        let v: Value = self
            .errors
            .iter()
            .map(|(k, n)| (k.clone(), json!(n)))
            .collect::<serde_json::Map<_, _>>()
            .into();
        self.f.stat("error answers and log counts", v);
        self.f.stat("client stream gaps", json!(self.gaps));
    }
}
