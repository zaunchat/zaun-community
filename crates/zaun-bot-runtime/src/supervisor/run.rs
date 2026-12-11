//! The supervisor loop: one bot instance, its inputs, timers and traps.

use crate::prelude::*;

use std::collections::VecDeque;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use crossbeam_channel::{Receiver, RecvTimeoutError, Sender, select};

use super::busy::BusyCall;
use super::message::Msg;
use super::timers::Timers;
use super::watchdog::{Watch, Watchdog};
use crate::convert::inbound::event::{event, events};
use crate::convert::inbound::interaction::interaction;
use crate::convert::outbound::command::choice;
use crate::imports::set_commands;
use crate::instance::{Instance, Parts};
use crate::report::{BotInput, RuntimeReport};

/// Traps within [`TRAP_WINDOW`] that disable a bot.
const TRAPS_TO_DISABLE: usize = 5;

const TRAP_WINDOW: Duration = Duration::from_secs(600);

struct Supervisor {
    parts: Parts,
    instance: Option<Instance>,
    traps: VecDeque<Instant>,
    retry_at: Option<Instant>,
    timers: Timers,
    watch: Sender<Watch>,
    disabled: bool,
    /// The bot's DM channels, for `is-dm` on message events (§8.15).
    dms: std::collections::HashSet<String>,
    /// The last `bot.ready`: an instance started again after a trap or a restart for new
    /// configuration hears it first, as the first one did.
    ready: Option<Value>,
}

/// Runs a bot until it is stopped (`stop`, or the sender dropped) or disabled. Once `stop`
/// is set, queued inputs are dropped unhandled.
pub(crate) fn run(
    parts: Parts,
    (rx, reviews): (&Receiver<Msg>, &Receiver<Msg>),
    stop: &AtomicBool,
    (watch, watch_rx): (Sender<Watch>, Receiver<Watch>),
) {
    let watchdog = {
        let (guards, link) = (Arc::clone(&parts.guards), Arc::clone(&parts.link));
        let (reports, bot_id) = (parts.reports.clone(), parts.bot_id.clone());
        std::thread::Builder::new()
            .name("zaun-bot-watch".to_owned())
            .spawn(move || {
                let w = Watchdog {
                    guards: &guards,
                    link: link.as_ref(),
                    reports: &reports,
                    bot_id: &bot_id,
                };
                super::watchdog::run(&watch_rx, &w);
            })
    };
    let mut s = Supervisor {
        parts,
        instance: None,
        traps: VecDeque::new(),
        retry_at: None,
        timers: Timers::default(),
        watch,
        disabled: false,
        dms: std::collections::HashSet::new(),
        ready: None,
    };
    if watchdog.is_err() {
        s.disable("could not start the watchdog thread");
    }
    s.ensure();
    while !s.disabled && !stop.load(Ordering::SeqCst) {
        let wait = s
            .timers
            .next_due()
            .map(|at| at.saturating_duration_since(crate::clock::now()));
        // A sender waits on every review item: it goes before any queued event.
        let gone = |_| RecvTimeoutError::Disconnected;
        let msg = match (reviews.try_recv(), wait) {
            (Ok(m), _) => Ok(m),
            (Err(_), Some(w)) => select! {
                recv(reviews) -> m => m.map_err(gone),
                recv(rx) -> m => m.map_err(gone),
                default(w) => Err(RecvTimeoutError::Timeout),
            },
            (Err(_), None) => select! {
                recv(reviews) -> m => m.map_err(gone),
                recv(rx) -> m => m.map_err(gone),
            },
        };
        if stop.load(Ordering::SeqCst) {
            break;
        }
        match msg {
            Ok(Msg::Input(input)) => s.handle(input),
            Ok(Msg::Config(config)) => s.configure(config),
            Ok(Msg::Review(id, item, deadline)) => s.review(id, &item, deadline),
            Err(RecvTimeoutError::Disconnected) => break,
            Err(RecvTimeoutError::Timeout) => s.fire_timers(),
        }
    }
    let _ = s.watch.send(Watch::Stop);
    drop(s);
    if let Ok(w) = watchdog {
        let _ = w.join();
    }
}

impl Supervisor {
    fn report(&self, r: RuntimeReport) {
        let _ = self.parts.reports.try_send(r);
    }

    fn disable(&mut self, reason: &str) {
        self.disabled = true;
        self.instance = None;
        self.report(RuntimeReport::Disabled {
            bot_id: self.parts.bot_id.clone(),
            reason: reason.to_owned(),
        });
    }

    fn trap(&mut self, e: &wasmtime::Error) {
        self.instance = None;
        self.timers.clear();
        let now = crate::clock::now();
        self.report(RuntimeReport::Trapped {
            bot_id: self.parts.bot_id.clone(),
            error: format!("{:#}", e.root_cause()),
        });
        self.traps.push_back(now);
        while self
            .traps
            .front()
            .is_some_and(|t| now.duration_since(*t) > TRAP_WINDOW)
        {
            self.traps.pop_front();
        }
        if self.traps.len() >= TRAPS_TO_DISABLE {
            self.disable("crashed 5 times in 10 minutes");
            return;
        }
        let shift = u32::try_from(self.traps.len()).unwrap_or(8).min(8);
        let backoff = Duration::from_millis(200u64 << shift).min(Duration::from_secs(30));
        self.retry_at = Some(now + backoff);
    }

    /// Starts the instance if there is none and the backoff has passed.
    fn ensure(&mut self) -> bool {
        if self.instance.is_some() {
            return true;
        }
        if self.retry_at.is_some_and(|at| crate::clock::now() < at) {
            return false;
        }
        let started = {
            let _busy = BusyCall::enter(&self.parts.busy);
            Instance::start(&self.parts)
        };
        match started {
            Ok((instance, registration)) => {
                let registered = match registration.commands.as_slice() {
                    [] => Ok(Vec::new()),
                    list => set_commands(instance.state(), list),
                };
                if let Err(e) = registered {
                    self.log(&format!(
                        "command registration refused: {} {}",
                        e.code,
                        e.detail.unwrap_or_default()
                    ));
                }
                self.instance = Some(instance);
                self.collect_timers();
                self.report(RuntimeReport::Started {
                    bot_id: self.parts.bot_id.clone(),
                });
                self.replay_ready()
            }
            Err(e) => {
                self.trap(&e);
                false
            }
        }
    }

    /// Hands a restarted instance the `ready` its predecessor had; `false` when it trapped.
    fn replay_ready(&mut self) -> bool {
        let (Some(ready), Some(i)) = (&self.ready, self.instance.as_mut()) else {
            return true;
        };
        let e = event(ready, &self.dms, self.parts.world.is_newest());
        match i.on_event(&e, &[]) {
            Ok(()) => {
                self.collect_timers();
                true
            }
            Err(err) => {
                self.trap(&err);
                false
            }
        }
    }

    fn log(&self, line: &str) {
        self.report(RuntimeReport::Note {
            bot_id: self.parts.bot_id.clone(),
            line: line.to_owned(),
        });
    }

    fn collect_timers(&mut self) {
        let Some(i) = self.instance.as_mut() else {
            return;
        };
        let dropped = self.timers.apply(i.take_timers(), crate::clock::now());
        if dropped > 0 {
            self.log(&format!("{dropped} timers dropped: too many"));
        }
    }

    /// Runs `f` on the instance; a trap drops it.
    fn with<R>(&mut self, f: impl FnOnce(&mut Instance) -> wasmtime::Result<R>) -> Option<R> {
        if !self.ensure() {
            return None;
        }
        let result = {
            let _busy = BusyCall::enter(&self.parts.busy);
            f(self.instance.as_mut()?)
        };
        match result {
            Ok(r) => {
                self.collect_timers();
                Some(r)
            }
            Err(e) => {
                self.trap(&e);
                None
            }
        }
    }

    fn handle(&mut self, input: BotInput) {
        let json = match &input {
            BotInput::Event(json) | BotInput::Interaction(json) => json,
            // `Runtime::deliver` turns these into `Msg::Review`.
            BotInput::Review { .. } => return,
            BotInput::Voice(notice) => {
                let e = crate::imports::voice_event(notice);
                self.with(|i| i.on_voice_event(&e));
                return;
            }
            BotInput::Track(json) => {
                if let Ok(v) = serde_json::from_str::<Value>(json) {
                    self.track_dms(&v);
                }
                return;
            }
        };
        let Ok(v) = serde_json::from_str::<Value>(json) else {
            self.log("unreadable input");
            return;
        };
        match input {
            BotInput::Event(_) => {
                self.track_dms(&v);
                let members = crate::event_members::of(&v);
                for e in events(&v, &self.dms, self.parts.world.is_newest()) {
                    self.with(|i| i.on_event(&e, &members));
                }
                // Kept after it was handled, so a start inside `with` does not replay it too.
                if v.get("type").and_then(Value::as_str) == Some("bot.ready") {
                    self.ready = Some(v);
                }
            }
            BotInput::Interaction(_) if v.get("type").and_then(Value::as_u64) == Some(4) => {
                self.autocomplete(&v)
            }
            BotInput::Interaction(_) => self.interaction(&v),
            BotInput::Voice(_) | BotInput::Track(_) | BotInput::Review { .. } => {}
        }
    }

    /// Runs `on-review` with the time left until `deadline`, and always reports a verdict:
    /// none (a trap, the time up, a bot without `on-review`) is `Unavailable`.
    fn review(&mut self, review_id: u64, json: &str, deadline: Instant) {
        let left = deadline.saturating_duration_since(crate::clock::now());
        let answer = match super::review::item(json) {
            Some(item) if !left.is_zero() => self.with(|i| i.on_review(&item, left)).flatten(),
            _ => None,
        };
        self.report(RuntimeReport::Verdict {
            bot_id: self.parts.bot_id.clone(),
            review_id,
            verdict: super::review::verdict(answer),
        });
    }

    /// Keeps the DM set current: everything open at `bot.ready`, then each `dm.created`.
    fn track_dms(&mut self, v: &Value) {
        match v.get("type").and_then(Value::as_str) {
            Some("bot.ready") => {
                if let Ok(answer) = self.parts.link.command("dm.list", None, "{}".to_owned()) {
                    let list: Value = serde_json::from_str(&answer).unwrap_or_default();
                    let ids = list["channels"].as_array().into_iter().flatten();
                    self.dms = ids
                        .filter_map(|c| c["channel_id"].as_str().map(str::to_owned))
                        .collect();
                }
            }
            Some("dm.created") => {
                if let Some(id) = v["body"]["channel_id"].as_str() {
                    self.dms.insert(id.to_owned());
                }
            }
            _ => {}
        }
    }

    fn autocomplete(&mut self, v: &Value) {
        let it = interaction(v);
        let Some(choices) = self.with(|i| i.on_autocomplete(&it)) else {
            return;
        };
        let list: Vec<Value> = choices.iter().take(25).map(choice).collect();
        let body =
            json!({ "interaction_id": it.interaction_id, "type": 8, "data": { "choices": list } });
        let answer = self
            .instance
            .as_ref()
            .map(|i| i.state().send("interaction.respond", None, &body));
        if let Some(Err(e)) = answer {
            self.log(&format!("autocomplete answer refused: {}", e.code));
        }
    }

    /// Runs `on-interaction`. Its auto-defer clock started when it reached the runtime
    /// (`Runtime::deliver`), so the watchdog may already have deferred it; one handed over
    /// another way starts its clock now.
    fn interaction(&mut self, v: &Value) {
        let it = interaction(v);
        let guards = Arc::clone(&self.parts.guards);
        if super::watchdog::arrive(&guards, v, crate::clock::now()).is_some() {
            let _ = self.watch.try_send(Watch::Wake);
        }
        self.with(|i| i.on_interaction(&it));
        super::watchdog::done(&guards, &it.interaction_id);
    }

    /// New configuration: `on-config-change` for a running 0.2.0 instance; a 0.1.0 one is
    /// restarted so `init` sees the values. A stopped instance gets them when it starts.
    fn configure(&mut self, config: Vec<(String, String)>) {
        self.parts.config = config;
        if self.instance.is_none() {
            return;
        }
        let config = self.parts.config.clone();
        if self.with(|i| i.on_config_change(&config)) == Some(false) {
            self.instance = None;
            self.timers.clear();
            self.ensure();
        }
    }

    fn fire_timers(&mut self) {
        while let Some((id, tag)) = self.timers.pop_due(crate::clock::now()) {
            if self.with(|i| i.on_timer(id, &tag)).is_none() {
                break;
            }
        }
    }
}
