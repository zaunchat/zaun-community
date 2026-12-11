//! One running bot instance: a wasmtime store with an empty WASI context (no files,
//! environment, arguments or sockets; stdout discarded, stderr kept for the log) and the
//! `zaun:bot` world. Each export call runs under the per-call epoch deadline.

use crate::prelude::*;

use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use std::time::Duration;

use crossbeam_channel::Sender;

use wasmtime::component::{Component, HasSelf, Linker, ResourceTable};
use wasmtime::{Store, UpdateDeadline};
use wasmtime_wasi::WasiCtxBuilder;
use wasmtime_wasi::p2::pipe::{MemoryOutputPipe, SinkOutputStream};

use crate::bindings::Bot;
use crate::bindings::zaun::bot::types::{
    Choice, Event, Interaction, Registration, ReviewItem, Verdict,
};
use crate::bindings::zaun::bot::voice::VoiceEvent;
use crate::kv::Kv;
use crate::limits::Limits;
use crate::report::{LogLevel, RuntimeReport};
use crate::state::{Guards, LogSink, TimerCmd};
use crate::v1::World;

/// Bytes of stderr one instance may write in its lifetime; writing more traps it.
const STDERR_MAX: usize = 1 << 20;

/// Epoch ticks for `d` (at least one).
fn ticks_for(d: Duration) -> u64 {
    let tick = crate::limits::EPOCH_TICK.as_millis().max(1);
    u64::try_from(d.as_millis() / tick)
        .unwrap_or(u64::MAX)
        .max(1)
}

/// Everything an instance is built from; kept by the supervisor across restarts.
pub(crate) struct Parts {
    pub(crate) bot_id: String,
    pub(crate) component: Component,
    pub(crate) linker: Arc<Linker<State>>,
    pub(crate) link: Arc<dyn HostLink>,
    pub(crate) grants: Arc<Grants>,
    pub(crate) http: Arc<HttpConfig>,
    pub(crate) limits: Limits,
    pub(crate) kv_path: Option<PathBuf>,
    pub(crate) reports: Sender<RuntimeReport>,
    pub(crate) guards: Guards,
    pub(crate) config: Vec<(String, String)>,
    /// The contract the component was built against.
    pub(crate) world: World,
    /// When the export call (or the start) running now began; `None` while idle.
    pub(crate) busy: Busy,
    /// The bot's HTTP and storage-write budgets, kept across restarts.
    pub(crate) paces: crate::pace::SharedPaces,
}

/// When the bot's thread entered the call it is in, for [`Runtime::status`](crate::Runtime::status).
pub(crate) type Busy = Arc<Mutex<Option<std::time::Instant>>>;

/// The linker for every bot: minimal WASI 0.2 plus the `zaun:bot` imports.
pub(crate) fn linker(engine: &wasmtime::Engine) -> wasmtime::Result<Linker<State>> {
    let mut linker = Linker::new(engine);
    wasmtime_wasi::p2::add_to_linker_sync(&mut linker)?;
    Bot::add_to_linker::<State, HasSelf<State>>(&mut linker, |s| s)?;
    crate::v1::add_to_linker(&mut linker)?;
    crate::v2::add_to_linker(&mut linker)?;
    crate::v3::add_to_linker(&mut linker)?;
    crate::v4::add_to_linker(&mut linker)?;
    crate::v5::add_to_linker(&mut linker)?;
    crate::v6::add_to_linker(&mut linker)?;
    Ok(linker)
}

/// A live instance's exports, by contract version.
enum Exports {
    /// 1.x, 0.6.0 or 0.5.0 (the same exports and types).
    Current(Bot),
    /// 0.4.0, or 0.3.0 (without `on-review`).
    V4(crate::v4::Exports),
    V2(crate::v2::Exports),
    V1(crate::v1::Exports),
}

/// A live instance.
pub(crate) struct Instance {
    store: Store<State>,
    bot: Exports,
    /// zaun:bot 1.2.0's `event-members.on-event`, when the bot exports it.
    event_members: Option<crate::event_members::OnEvent>,
    ticks: u64,
    stderr: MemoryOutputPipe,
    stderr_seen: usize,
}

impl Instance {
    /// Instantiates the component and calls `init`.
    pub(crate) fn start(parts: &Parts) -> wasmtime::Result<(Self, Registration)> {
        let stderr = MemoryOutputPipe::new(STDERR_MAX);
        let wasi = WasiCtxBuilder::new()
            .stdout(SinkOutputStream)
            .stderr(stderr.clone())
            .allow_tcp(false)
            .allow_udp(false)
            .allow_ip_name_lookup(false)
            .build();
        let kv = match &parts.kv_path {
            Some(path) => Some(Kv::open(path, parts.grants.capabilities.storage_bytes)?),
            None => None,
        };
        let state = State {
            wasi,
            table: ResourceTable::new(),
            limits: parts.limits.store_limits(),
            link: Arc::clone(&parts.link),
            grants: Arc::clone(&parts.grants),
            http: Arc::clone(&parts.http),
            streams: crate::http::Streams::default(),
            kv,
            log: LogSink::new(parts.bot_id.clone(), parts.reports.clone()),
            timers: Vec::new(),
            next_timer: 0,
            guards: Arc::clone(&parts.guards),
            call_started: crate::clock::now(),
            waited: std::cell::Cell::default(),
            budget: None,
            paces: Arc::clone(&parts.paces),
            pace_limits: (
                parts.limits.http_per_minute,
                parts.limits.storage_writes_per_minute,
            ),
        };
        let mut store = Store::new(parts.component.engine(), state);
        store.limiter(|s| &mut s.limits);
        let ticks = parts.limits.deadline_ticks();
        store.set_epoch_deadline(ticks);
        // At the deadline, time spent waiting on the host does not count: the call goes on
        // until its guest time reaches the limit.
        let limit = Duration::from_millis(u64::from(parts.limits.cpu_ms_per_call));
        let wall = Duration::from_millis(u64::from(
            parts
                .limits
                .wall_ms_per_call
                .max(parts.limits.cpu_ms_per_call),
        ));
        store.epoch_deadline_callback(move |ctx| {
            // A call with a budget of its own (`on-review`) stops at it, whichever is first.
            let budget = ctx.data().budget;
            let limit = budget.map_or(limit, |b| b.min(limit));
            let wall = budget.map_or(wall, |b| b.min(wall));
            let left = limit.saturating_sub(ctx.data().guest_time());
            let wall_left = wall.saturating_sub(ctx.data().wall_time());
            if left.is_zero() || wall_left.is_zero() {
                return Err(wasmtime::Trap::Interrupt.into());
            }
            Ok(UpdateDeadline::Continue(ticks_for(left.min(wall_left))))
        });
        let mut event_members = None;
        let bot = match parts.world {
            World::One | World::V6 | World::V5 => {
                let instance = parts.linker.instantiate(&mut store, &parts.component)?;
                event_members = crate::event_members::lookup(&mut store, &instance);
                Exports::Current(Bot::new(&mut store, &instance)?)
            }
            World::V4 | World::V3 => Exports::V4(crate::v4::Exports::instantiate(
                &mut store,
                &parts.component,
                &parts.linker,
                parts.world == World::V4,
            )?),
            World::V2 => Exports::V2(crate::v2::Exports::instantiate(
                &mut store,
                &parts.component,
                &parts.linker,
            )?),
            World::V1 => Exports::V1(crate::v1::Exports::instantiate(
                &mut store,
                &parts.component,
                &parts.linker,
            )?),
        };
        let mut me = Self {
            store,
            bot,
            event_members,
            ticks,
            stderr,
            stderr_seen: 0,
        };
        let config = parts.config.clone();
        let registration = me.call(|bot, store| match bot {
            Exports::Current(b) => b.call_init(store, &config),
            Exports::V4(b) => b.init(store, &config),
            Exports::V2(b) => b.init(store, &config),
            Exports::V1(b) => b.init(store, &config),
        })?;
        Ok((me, registration))
    }

    fn call<R>(
        &mut self,
        f: impl FnOnce(&Exports, &mut Store<State>) -> wasmtime::Result<R>,
    ) -> wasmtime::Result<R> {
        self.store.set_epoch_deadline(self.ticks);
        self.store.data_mut().begin_call();
        let result = f(&self.bot, &mut self.store);
        self.flush_stderr();
        result
    }

    /// [`Self::call`] within `budget` too (and never past the instance's own limits).
    fn call_within<R>(
        &mut self,
        budget: Duration,
        f: impl FnOnce(&Exports, &mut Store<State>) -> wasmtime::Result<R>,
    ) -> wasmtime::Result<R> {
        self.store.data_mut().budget = Some(budget);
        self.store
            .set_epoch_deadline(ticks_for(budget).min(self.ticks));
        self.store.data_mut().begin_call();
        let result = f(&self.bot, &mut self.store);
        self.store.data_mut().budget = None;
        self.flush_stderr();
        result
    }

    /// Sends new stderr output to the log, line by line.
    fn flush_stderr(&mut self) {
        let all = self.stderr.contents();
        let Some(new) = all.get(self.stderr_seen..) else {
            return;
        };
        self.stderr_seen = all.len();
        for line in String::from_utf8_lossy(new)
            .lines()
            .filter(|l| !l.trim().is_empty())
        {
            self.store.data_mut().log.line(LogLevel::Warn, line);
        }
    }

    /// Delivers `e`, with the members it names to a bot that exports `event-members`.
    pub(crate) fn on_event(
        &mut self,
        e: &Event,
        members: &[crate::event_members::MemberSummary],
    ) -> wasmtime::Result<()> {
        if let Some(f) = self.event_members {
            return self.call(|_, store| f.call(store, (e.clone(), members.to_vec())));
        }
        self.call(|bot, store| match bot {
            Exports::Current(b) => b.call_on_event(store, e),
            Exports::V4(b) => b.on_event(store, e),
            Exports::V2(b) => b.on_event(store, e),
            Exports::V1(b) => b.on_event(store, e),
        })
    }

    pub(crate) fn on_interaction(&mut self, i: &Interaction) -> wasmtime::Result<()> {
        self.call(|bot, store| match bot {
            Exports::Current(b) => b.call_on_interaction(store, i),
            Exports::V4(b) => b.on_interaction(store, i),
            Exports::V2(b) => b.on_interaction(store, i),
            Exports::V1(b) => b.on_interaction(store, i),
        })
    }

    pub(crate) fn on_autocomplete(&mut self, i: &Interaction) -> wasmtime::Result<Vec<Choice>> {
        self.call(|bot, store| match bot {
            Exports::Current(b) => b.call_on_autocomplete(store, i),
            Exports::V4(b) => b.on_autocomplete(store, i),
            Exports::V2(b) => b.on_autocomplete(store, i),
            Exports::V1(b) => b.on_autocomplete(store, i),
        })
    }

    pub(crate) fn on_timer(&mut self, id: u64, tag: &str) -> wasmtime::Result<()> {
        self.call(|bot, store| match bot {
            Exports::Current(b) => b.call_on_timer(store, id, tag),
            Exports::V4(b) => b.on_timer(store, id, tag),
            Exports::V2(b) => b.on_timer(store, id, tag),
            Exports::V1(b) => b.on_timer(store, id, tag),
        })
    }

    pub(crate) fn on_voice_event(&mut self, e: &VoiceEvent) -> wasmtime::Result<()> {
        self.call(|bot, store| match bot {
            Exports::Current(b) => b.call_on_voice_event(store, e),
            Exports::V4(b) => b.on_voice_event(store, e),
            Exports::V2(b) => b.on_voice_event(store, e),
            Exports::V1(b) => b.on_voice_event(store, e),
        })
    }

    /// Delivers new configuration. `false` when the bot has no `on-config-change` (0.1.0):
    /// the caller restarts it instead, so `init` sees the values.
    pub(crate) fn on_config_change(
        &mut self,
        config: &[(String, String)],
    ) -> wasmtime::Result<bool> {
        self.call(|bot, store| match bot {
            Exports::Current(b) => b.call_on_config_change(store, config).map(|()| true),
            Exports::V4(b) => b.on_config_change(store, config).map(|()| true),
            Exports::V2(b) => b.on_config_change(store, config).map(|()| true),
            Exports::V1(_) => Ok(false),
        })
    }

    /// `on-review` within `budget`; `None` for a bot built before 0.4.0, which has none.
    pub(crate) fn on_review(
        &mut self,
        item: &ReviewItem,
        budget: Duration,
    ) -> wasmtime::Result<Option<Verdict>> {
        let reviews = match &self.bot {
            Exports::Current(_) => true,
            Exports::V4(b) => b.reviews(),
            Exports::V2(_) | Exports::V1(_) => false,
        };
        if !reviews {
            return Ok(None);
        }
        self.call_within(budget, |bot, store| match bot {
            Exports::Current(b) => b.call_on_review(store, item).map(Some),
            Exports::V4(b) => b.on_review(store, item),
            Exports::V2(_) | Exports::V1(_) => Ok(None),
        })
    }

    /// The timer requests made since the last call.
    pub(crate) fn take_timers(&mut self) -> Vec<TimerCmd> {
        std::mem::take(&mut self.store.data_mut().timers)
    }

    /// The store data, for host-side calls between exports (registration).
    pub(crate) fn state(&self) -> &State {
        self.store.data()
    }
}
