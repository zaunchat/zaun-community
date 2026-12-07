//! The runtime the host drives: load, feed and unload bots, and read their reports.

use crate::prelude::*;

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;

use crossbeam_channel::{Receiver, Sender, TrySendError};
use wasmtime::component::Linker;

use crate::engine::Shared;
use crate::instance::{Busy, Parts, linker};
use crate::limits::Limits;
use crate::report::{BotInput, RuntimeReport};
use crate::state::Guards;
use crate::supervisor::{self, Msg, Watch, watchdog};
use crate::v1::World;

/// Wake-ups queued for a bot's watchdog; more are not needed, one wakes it to look at all.
const WATCH_QUEUE: usize = 16;
/// Review items waiting for a bot (the host holds at most 200 per community); beyond it
/// `deliver` reports the bot busy and the host does without its verdict.
const REVIEW_QUEUE: usize = 256;

/// Host-wide settings.
#[derive(Debug, Clone, Default)]
pub struct RuntimeConfig {
    /// Compiled-code cache (`<data_dir>/bots/cache`); `None` compiles every time.
    pub cache_dir: Option<PathBuf>,
    /// Where each bot's storage lives: `<storage_dir>/<bot_id>/kv.db`.
    pub storage_dir: PathBuf,
    /// Outbound HTTPS settings.
    pub http: HttpConfig,
}

/// Why the runtime refused.
#[derive(Debug, thiserror::Error)]
pub enum RuntimeError {
    /// The engine, the compiler or a thread could not start.
    #[error("bot runtime: {0}")]
    Engine(String),
    /// A bot with this id is already loaded.
    #[error("bot already loaded")]
    AlreadyLoaded,
    /// No bot with this id is loaded (or it was disabled).
    #[error("bot not loaded")]
    NotLoaded,
    /// The bot's queue is full.
    #[error("bot busy")]
    Busy,
}

struct Loaded {
    tx: Sender<Msg>,
    /// Review items, served before `tx`.
    reviews: Sender<Msg>,
    /// Its interactions not yet handled, and the watchdog that defers them.
    guards: Guards,
    watch: Sender<Watch>,
    busy: Busy,
    /// Set by [`Runtime::unload`]: the bot's thread handles nothing more.
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

/// What a loaded bot's thread is doing, for a host's watchdog.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BotStatus {
    /// Inputs waiting in its queue.
    pub queued: usize,
    /// How long the call it is in has run (an export call, or starting the instance); `None`
    /// while it waits for input.
    pub busy_for: Option<std::time::Duration>,
}

/// The hosted-bot runtime.
pub struct Runtime {
    shared: Arc<Shared>,
    linker: Arc<Linker<State>>,
    config: RuntimeConfig,
    bots: Mutex<HashMap<String, Loaded>>,
    /// Unloaded bots' threads, finishing their last call: a new load of the same bot waits
    /// for its own before it starts, and dropping the runtime waits for all.
    retiring: Mutex<HashMap<String, JoinHandle<()>>>,
    reports_tx: Sender<RuntimeReport>,
    reports: Receiver<RuntimeReport>,
}

impl std::fmt::Debug for Runtime {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Runtime")
            .field("config", &self.config)
            .finish_non_exhaustive()
    }
}

impl Runtime {
    /// Starts the engine and its epoch ticker.
    ///
    /// # Errors
    /// [`RuntimeError::Engine`].
    pub fn start(config: RuntimeConfig) -> Result<Self, RuntimeError> {
        let engine_err = |e: wasmtime::Error| RuntimeError::Engine(format!("{e:#}"));
        let shared = Shared::new(config.cache_dir.as_deref()).map_err(engine_err)?;
        let linker = linker(&shared.engine).map_err(engine_err)?;
        let (reports_tx, reports) = crossbeam_channel::bounded(4_096);
        Ok(Self {
            shared: Arc::new(shared),
            linker: Arc::new(linker),
            config,
            bots: Mutex::new(HashMap::new()),
            retiring: Mutex::new(HashMap::new()),
            reports_tx,
            reports,
        })
    }

    /// Starts the bot's thread, which compiles `component`, waits for this bot's previous
    /// thread (if [`unload`](Self::unload) left one finishing), then instantiates it and
    /// calls `init` (registering its commands through `link`). It returns at once: compiling
    /// a large component (a JavaScript bot) takes seconds, and the caller serves every other
    /// bot. Inputs delivered meanwhile wait in the bot's queue. A component that does not
    /// compile, or is not a `zaun:bot` world this runtime runs, disables the bot
    /// ([`RuntimeReport::Disabled`]). `bot_id` must be a file-name-safe id (the host's
    /// base64url `BotId`).
    ///
    /// # Errors
    /// [`RuntimeError::AlreadyLoaded`], [`RuntimeError::Engine`].
    pub fn load(
        &self,
        bot_id: &str,
        component: &[u8],
        grants: Grants,
        limits: Limits,
        link: Box<dyn HostLink>,
        config: Vec<(String, String)>,
    ) -> Result<(), RuntimeError> {
        safe_id(bot_id)?;
        let mut bots = self
            .bots
            .lock()
            .map_err(|_| RuntimeError::Engine("poisoned".to_owned()))?;
        if bots.contains_key(bot_id) {
            return Err(RuntimeError::AlreadyLoaded);
        }
        let kv_path = (grants.capabilities.storage_bytes > 0)
            .then(|| self.config.storage_dir.join(bot_id))
            .map(|dir| private_dir(&dir).map(|()| dir.join("kv.db")))
            .transpose()
            .map_err(|e| RuntimeError::Engine(format!("storage: {e}")))?;
        let limits = Limits {
            storage_bytes: grants.capabilities.storage_bytes,
            ..limits
        };
        let previous = self.retiring.lock().ok().and_then(|mut r| r.remove(bot_id));
        let start = Start {
            bot_id: bot_id.to_owned(),
            component: component.to_vec(),
            shared: Arc::clone(&self.shared),
            linker: Arc::clone(&self.linker),
            link: Arc::from(link),
            grants: Arc::new(grants),
            http: Arc::new(self.config.http.clone()),
            limits,
            kv_path,
            reports: self.reports_tx.clone(),
            config,
            busy: Busy::default(),
            guards: Guards::default(),
        };
        let stop = Arc::new(AtomicBool::new(false));
        let busy = Arc::clone(&start.busy);
        let guards = Arc::clone(&start.guards);
        let (tx, rx) = crossbeam_channel::bounded(limits.queue_len.max(1));
        let (reviews, review_rx) = crossbeam_channel::bounded(REVIEW_QUEUE);
        let (watch, watch_rx) = crossbeam_channel::bounded(WATCH_QUEUE);
        let watcher = (watch.clone(), watch_rx);
        let thread = {
            let stop = Arc::clone(&stop);
            std::thread::Builder::new()
                .name(format!("zaun-bot-{bot_id}"))
                .spawn(move || {
                    let Some(parts) = start.parts() else { return };
                    if let Some(previous) = previous {
                        let _ = previous.join();
                    }
                    supervisor::run(parts, (&rx, &review_rx), &stop, watcher);
                })
                .map_err(|e| RuntimeError::Engine(format!("thread: {e}")))?
        };
        bots.insert(
            bot_id.to_owned(),
            Loaded {
                tx,
                reviews,
                guards,
                watch,
                busy,
                stop,
                thread: Some(thread),
            },
        );
        Ok(())
    }

    /// Queues an input for the bot without blocking (a review item in a queue of its own,
    /// served first).
    ///
    /// # Errors
    /// [`RuntimeError::NotLoaded`] (unknown or disabled), [`RuntimeError::Busy`].
    pub fn deliver(&self, bot_id: &str, input: BotInput) -> Result<(), RuntimeError> {
        let bots = self
            .bots
            .lock()
            .map_err(|_| RuntimeError::Engine("poisoned".to_owned()))?;
        let bot = bots.get(bot_id).ok_or(RuntimeError::NotLoaded)?;
        // An interaction's auto-defer clock starts now, as it arrives, not when its handler
        // starts (specification §8.14).
        let watched = match &input {
            BotInput::Interaction(json) => serde_json::from_str(json)
                .ok()
                .and_then(|v| watchdog::arrive(&bot.guards, &v, crate::clock::now())),
            _ => None,
        };
        let (queue, msg) = match input {
            BotInput::Review {
                review_id,
                item,
                within,
            } => {
                let deadline = crate::clock::now() + within;
                (&bot.reviews, Msg::Review(review_id, item, deadline))
            }
            other => (&bot.tx, Msg::Input(other)),
        };
        let queued = queue.try_send(msg).map_err(|e| match e {
            TrySendError::Full(_) => RuntimeError::Busy,
            TrySendError::Disconnected(_) => RuntimeError::NotLoaded,
        });
        if let Some(id) = watched {
            match queued {
                Ok(()) => drop(bot.watch.try_send(Watch::Wake)),
                Err(_) => watchdog::done(&bot.guards, &id),
            }
        }
        queued
    }

    /// Hands the bot new configuration values (every declared key, as for `init`): a 0.2.0
    /// bot gets `on-config-change`, a 0.1.0 one restarts.
    ///
    /// # Errors
    /// [`RuntimeError::NotLoaded`], [`RuntimeError::Busy`].
    pub fn configure(
        &self,
        bot_id: &str,
        config: Vec<(String, String)>,
    ) -> Result<(), RuntimeError> {
        let bots = self
            .bots
            .lock()
            .map_err(|_| RuntimeError::Engine("poisoned".to_owned()))?;
        let bot = bots.get(bot_id).ok_or(RuntimeError::NotLoaded)?;
        bot.tx.try_send(Msg::Config(config)).map_err(|e| match e {
            TrySendError::Full(_) => RuntimeError::Busy,
            TrySendError::Disconnected(_) => RuntimeError::NotLoaded,
        })
    }

    /// Stops the bot after its current call, without waiting for it: inputs still queued
    /// are dropped, and the thread finishes in the background (a new [`load`](Self::load)
    /// of the same bot starts once it has). Never blocks on the bot, whose last call may wait
    /// on its caller.
    pub fn unload(&self, bot_id: &str) {
        let loaded = self.bots.lock().ok().and_then(|mut b| b.remove(bot_id));
        let Some(mut bot) = loaded else { return };
        bot.stop.store(true, Ordering::SeqCst);
        // Its queued interactions are dropped unhandled: the watchdog defers none of them. One
        // already deferred stays, so the call still running can answer it late.
        if let Ok(mut all) = bot.guards.map.lock() {
            all.retain(|_, g| g.responded);
        }
        // Dropping the sender wakes a thread waiting for input.
        drop(bot.tx);
        if let (Some(t), Ok(mut retiring)) = (bot.thread.take(), self.retiring.lock()) {
            retiring.retain(|_, t| !t.is_finished());
            retiring.insert(bot_id.to_owned(), t);
        }
    }

    /// Stops the bot (as [`unload`](Self::unload)) and deletes its storage folder
    /// (`<storage_dir>/<bot_id>`: `kv.db` and the rest) once its thread has finished, on a
    /// thread of its own, so the caller never waits on the bot.
    ///
    /// # Errors
    /// [`RuntimeError::Engine`] for an id that is not base64url, or when the thread cannot
    /// start.
    pub fn delete_data(&self, bot_id: &str) -> Result<(), RuntimeError> {
        safe_id(bot_id)?;
        self.unload(bot_id);
        let last = self.retiring.lock().ok().and_then(|mut r| r.remove(bot_id));
        let dir = self.config.storage_dir.join(bot_id);
        let reports = self.reports_tx.clone();
        let id = bot_id.to_owned();
        std::thread::Builder::new()
            .name(format!("zaun-bot-delete-{bot_id}"))
            .spawn(move || {
                if let Some(t) = last {
                    let _ = t.join();
                }
                match std::fs::remove_dir_all(&dir) {
                    Ok(()) => {}
                    Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                    Err(e) => {
                        let _ = reports.try_send(RuntimeReport::Log {
                            bot_id: id,
                            level: crate::report::LogLevel::Warn,
                            line: format!("storage not deleted: {e}"),
                        });
                    }
                }
            })
            .map(drop)
            .map_err(|e| RuntimeError::Engine(format!("thread: {e}")))
    }

    /// What the bot's thread is doing: its queue and the call it is in. `None` when it is
    /// not loaded.
    #[must_use]
    pub fn status(&self, bot_id: &str) -> Option<BotStatus> {
        let bots = self.bots.lock().ok()?;
        let bot = bots.get(bot_id)?;
        let since = *bot
            .busy
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        Some(BotStatus {
            queued: bot.tx.len() + bot.reviews.len(),
            busy_for: since.map(|t| crate::clock::now().saturating_duration_since(t)),
        })
    }

    /// The ids of the loaded bots.
    #[must_use]
    pub fn loaded(&self) -> Vec<String> {
        self.bots
            .lock()
            .map(|b| b.keys().cloned().collect())
            .unwrap_or_default()
    }

    /// Reports from every bot (started, trapped, disabled, auto-deferred, log lines).
    #[must_use]
    pub fn reports(&self) -> Receiver<RuntimeReport> {
        self.reports.clone()
    }
}

/// Creates `dir` (and its parents) for the host's user only, narrowing an existing one.
fn private_dir(dir: &std::path::Path) -> std::io::Result<()> {
    use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
    std::fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(dir)?;
    std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700))
}

/// `bot_id` names a folder under the storage directory: base64url only.
fn safe_id(bot_id: &str) -> Result<(), RuntimeError> {
    if bot_id.is_empty()
        || !bot_id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
    {
        return Err(RuntimeError::Engine("bot id must be base64url".to_owned()));
    }
    Ok(())
}

impl Drop for Runtime {
    fn drop(&mut self) {
        for id in self.loaded() {
            self.unload(&id);
        }
        let retiring = self
            .retiring
            .lock()
            .map(|mut r| std::mem::take(&mut *r))
            .unwrap_or_default();
        for (_, t) in retiring {
            let _ = t.join();
        }
    }
}

/// What a bot's thread builds its [`Parts`] from, off the caller's thread.
struct Start {
    bot_id: String,
    component: Vec<u8>,
    shared: Arc<Shared>,
    linker: Arc<Linker<State>>,
    link: Arc<dyn HostLink>,
    grants: Arc<Grants>,
    http: Arc<HttpConfig>,
    limits: Limits,
    kv_path: Option<PathBuf>,
    reports: Sender<RuntimeReport>,
    config: Vec<(String, String)>,
    busy: Busy,
    guards: Guards,
}

impl Start {
    /// Compiles (or loads from the cache) the component; a failure disables the bot.
    fn parts(self) -> Option<Parts> {
        let compiled = self
            .shared
            .compile(&self.component)
            .map_err(|e| format!("{e:#}"))
            .and_then(|c| World::of(&self.shared.engine, &c).map(|w| (c, w)));
        let (component, world) = match compiled {
            Ok(cw) => cw,
            Err(e) => {
                let _ = self.reports.try_send(RuntimeReport::Disabled {
                    bot_id: self.bot_id,
                    reason: format!("invalid component: {e}"),
                });
                return None;
            }
        };
        Some(Parts {
            bot_id: self.bot_id,
            component,
            linker: self.linker,
            link: self.link,
            grants: self.grants,
            http: self.http,
            limits: self.limits,
            kv_path: self.kv_path,
            reports: self.reports,
            guards: self.guards,
            config: self.config,
            world,
            busy: self.busy,
        })
    }
}
