//! The soak test (`live_soak`): several real clients and hosted bots against a real
//! `zaun-host` on a local relay for a long session, through restarts, crashes, a self-update,
//! network cuts and a relay restart, with invariants checked as it goes and at the end. See
//! `scripts/soak/run.sh` and the README's "Soak test".
#![allow(dead_code, clippy::unwrap_used, clippy::expect_used)]

pub mod bots;
pub mod chaos;
pub mod checks;
pub mod config;
pub mod host;
pub mod jobs;
pub mod ledger;
pub mod member;
pub mod net;
pub mod report;
pub mod update;
pub mod util;
pub mod workload;
pub mod world;

use serde_json::json;
use zaun_community_protocol::bits::Permissions;

use config::Config;
use host::Stop;
use member::Tag;
use util::{now_ms, sleep_ms};
use world::{Chan, World};

impl World {
    /// The channels, the role and the bots the workload uses.
    fn setup(&mut self) {
        for name in ["random", "counting", "welcome", "giveaways"] {
            match self.call(
                0,
                "channel.create",
                json!({"kind": {"t": "text"}, "name": name}),
                None,
                60,
            ) {
                Ok(c) => {
                    let id = c["channel_id"].as_str().unwrap().to_owned();
                    if matches!(name, "random") {
                        self.chans.push(Chan {
                            name: name.into(),
                            id: id.clone(),
                        });
                    }
                    self.chans_extra(name, id);
                }
                Err(e) => self
                    .f
                    .fail("soak.harness", format!("channel.create {name}: {e}")),
            }
        }
        match self.call(
            0,
            "channel.create",
            json!({"kind": {"t": "voice"}, "name": "lounge"}),
            None,
            60,
        ) {
            Ok(c) => {
                self.voice = Some(Chan {
                    name: "lounge".into(),
                    id: c["channel_id"].as_str().unwrap().to_owned(),
                })
            }
            Err(e) => self
                .f
                .fail("soak.harness", format!("channel.create voice: {e}")),
        }
        match self.call(0, "role.create", json!({"name": "soakers"}), None, 60) {
            Ok(r) => self.role = r["role_id"].as_str().map(str::to_owned),
            Err(e) => self.f.fail("soak.harness", format!("role.create: {e}")),
        }
        // Everyone may keep files in #general (the host stores them and puts them up once).
        let general = self.chans[0].id.clone();
        let keep = json!({
            "set": [{"target": {"t": "role", "c": "AAAAAAAAAAAAAAAAAAAAAA"},
                "allow": Permissions::KEEP_FILES.bits().to_string(), "deny": "0"}],
            "remove": [],
        });
        if let Err(e) = self.call(0, "channel.permissions.update", keep, Some(&general), 60) {
            self.f
                .fail("soak.harness", format!("KEEP_FILES on #general: {e}"));
        }
        self.install_bots();
    }

    /// Channels kept by name only (counting, welcome, giveaways): not used for chatter.
    fn chans_extra(&mut self, name: &str, id: String) {
        if name != "random" {
            self.extra.push(Chan {
                name: name.into(),
                id,
            });
        }
    }

    fn write_report(&mut self) {
        self.error_stats();
        let clients: Vec<_> = self
            .members
            .iter()
            .map(|m| json!({"name": m.name, "core": m.core, "welcomes": m.welcomes.len(), "frames_in": m.frames_in,
                            "frames_out": m.frames_out, "reconnects": m.proxy.accepted.load(std::sync::atomic::Ordering::Relaxed)}))
            .collect();
        self.f.stat("clients", json!(clients));
        self.f.stat(
            "messages posted (answered)",
            json!(self.ledger.msgs.iter().filter(|m| m.id.is_some()).count()),
        );
        self.f.stat("host starts", json!(self.host.starts));
        self.f.stat(
            "bots installed",
            json!(
                self.bots
                    .installed
                    .iter()
                    .map(|b| b.app_id.clone())
                    .collect::<Vec<_>>()
            ),
        );
        let from = self
            .cfg
            .from
            .as_ref()
            .map_or("none".to_owned(), |(_, v)| v.clone());
        let head = format!(
            "seed `{}`, mode `{}`, {} min of workload, {} clients, update from `{from}` to `{}`, \
             attachments {}, desync chaos {}. Output: `{}`.",
            self.cfg.seed,
            self.cfg.mode,
            self.cfg.secs / 60,
            self.cfg.clients,
            zaun_host::update::Version::current(),
            if self.cfg.xftp.is_some() { "on" } else { "off" },
            if self.cfg.desync { "on" } else { "off" },
            self.run.display()
        );
        let lat = self.ledger.latency.clone();
        self.f.write(&self.run, &head, &lat);
    }
}

/// Runs the soak configured by the environment; returns `None` without a relay.
pub fn run() -> Option<bool> {
    let cfg = Config::from_env()?;
    let secs = cfg.secs;
    let mut w = World::new(cfg);
    w.setup();
    let mut chaos_rng = util::Rng::new(w.cfg.seed.wrapping_mul(31));
    let plan = chaos::schedule(
        secs,
        &mut chaos_rng,
        w.cfg.from.is_some(),
        w.cfg.desync,
        w.cfg.smp_script.is_some(),
    );
    w.log.line(format!("chaos plan: {plan:?}"));
    w.event(format!("workload starts for {secs} s"));
    let start = now_ms();
    let end = start + secs * 1000;
    let mut plan = plan.into_iter().peekable();
    let mut next_act = now_ms();
    let mut tick = 0u64;
    let mut next_tick = now_ms() + 1000;
    let gap = (1000.0 / w.cfg.rate) as u64;
    while now_ms() < end {
        w.pump();
        w.tick_jobs();
        let now = now_ms();
        if now >= next_act {
            if w.host_up {
                w.act();
            }
            next_act = now + gap / 2 + w.rng.range(0, gap);
        }
        if let Some((at, _)) = plan.peek()
            && now >= start + at
        {
            let (_, c) = plan.next().unwrap();
            w.chaos(c);
        }
        if now >= next_tick {
            tick += 1;
            next_tick += 1000;
            w.periodic(tick);
            if tick.is_multiple_of(60) {
                let posted = w.ledger.msgs.len();
                w.log.line(format!(
                    "{posted} posts so far; states {:?}",
                    w.members
                        .iter()
                        .filter(|m| m.core)
                        .map(|m| m.state())
                        .collect::<Vec<_>>()
                ));
                w.write_report();
            }
        }
        sleep_ms(5);
    }
    w.event("workload ends; final checks");
    w.final_checks();
    w.write_report();
    for m in &mut w.members {
        m.sleep();
    }
    w.host.stop(Stop::Term);
    // Read with the host stopped: a reader beside the running host does not always see what
    // sits in its write-ahead logs.
    w.final_recorder();
    w.final_bot_logs();
    w.event("done");
    let _ = Tag::None;
    let failed = w.f.failed();
    w.write_report();
    Some(!failed)
}
