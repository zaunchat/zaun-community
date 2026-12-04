//! The runtime the host drives: load, feed and unload bots, and read their reports.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;

use crossbeam_channel::{Receiver, Sender, TrySendError};
use wasmtime::component::Linker;

use crate::engine::Shared;
use crate::grants::Grants;
use crate::http::HttpConfig;
use crate::instance::{Parts, linker};
use crate::limits::Limits;
use crate::link::HostLink;
use crate::report::{BotInput, RuntimeReport};
use crate::state::State;
use crate::supervisor::{self, Msg};
use crate::v1::World;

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
    /// The component is not a valid `zaun:bot` component.
    #[error("invalid component: {0}")]
    Component(String),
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
    thread: Option<JoinHandle<()>>,
}

/// The hosted-bot runtime.
pub struct Runtime {
    shared: Arc<Shared>,
    linker: Arc<Linker<State>>,
    config: RuntimeConfig,
    bots: Mutex<HashMap<String, Loaded>>,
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
            reports_tx,
            reports,
        })
    }

    /// Compiles `component` and starts the bot's thread, which instantiates it and calls
    /// `init` (registering its commands through `link`). `bot_id` must be a file-name-safe
    /// id (the host's base64url `BotId`).
    ///
    /// # Errors
    /// [`RuntimeError::Component`], [`RuntimeError::AlreadyLoaded`], [`RuntimeError::Engine`].
    pub fn load(
        &self,
        bot_id: &str,
        component: &[u8],
        grants: Grants,
        limits: Limits,
        link: Box<dyn HostLink>,
        config: Vec<(String, String)>,
    ) -> Result<(), RuntimeError> {
        if bot_id.is_empty()
            || !bot_id
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
        {
            return Err(RuntimeError::Engine("bot id must be base64url".to_owned()));
        }
        let mut bots = self
            .bots
            .lock()
            .map_err(|_| RuntimeError::Engine("poisoned".to_owned()))?;
        if bots.contains_key(bot_id) {
            return Err(RuntimeError::AlreadyLoaded);
        }
        let component = self
            .shared
            .compile(component)
            .map_err(|e| RuntimeError::Component(format!("{e:#}")))?;
        let world = World::of(&self.shared.engine, &component).map_err(RuntimeError::Component)?;
        let kv_path = (grants.capabilities.storage_bytes > 0)
            .then(|| self.config.storage_dir.join(bot_id))
            .map(|dir| std::fs::create_dir_all(&dir).map(|()| dir.join("kv.db")))
            .transpose()
            .map_err(|e| RuntimeError::Engine(format!("storage: {e}")))?;
        let limits = Limits {
            storage_bytes: grants.capabilities.storage_bytes,
            ..limits
        };
        let parts = Parts {
            bot_id: bot_id.to_owned(),
            component,
            linker: Arc::clone(&self.linker),
            link: Arc::from(link),
            grants: Arc::new(grants),
            http: Arc::new(self.config.http.clone()),
            limits,
            kv_path,
            reports: self.reports_tx.clone(),
            guard: Arc::default(),
            config,
            world,
        };
        let (tx, rx) = crossbeam_channel::bounded(limits.queue_len.max(1));
        let thread = std::thread::Builder::new()
            .name(format!("zaun-bot-{bot_id}"))
            .spawn(move || supervisor::run(parts, &rx))
            .map_err(|e| RuntimeError::Engine(format!("thread: {e}")))?;
        bots.insert(
            bot_id.to_owned(),
            Loaded {
                tx,
                thread: Some(thread),
            },
        );
        Ok(())
    }

    /// Queues an input for the bot without blocking.
    ///
    /// # Errors
    /// [`RuntimeError::NotLoaded`] (unknown or disabled), [`RuntimeError::Busy`].
    pub fn deliver(&self, bot_id: &str, input: BotInput) -> Result<(), RuntimeError> {
        let bots = self
            .bots
            .lock()
            .map_err(|_| RuntimeError::Engine("poisoned".to_owned()))?;
        let bot = bots.get(bot_id).ok_or(RuntimeError::NotLoaded)?;
        bot.tx.try_send(Msg::Input(input)).map_err(|e| match e {
            TrySendError::Full(_) => RuntimeError::Busy,
            TrySendError::Disconnected(_) => RuntimeError::NotLoaded,
        })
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

    /// Stops the bot after its current call and waits for its thread.
    pub fn unload(&self, bot_id: &str) {
        let loaded = self.bots.lock().ok().and_then(|mut b| b.remove(bot_id));
        if let Some(mut bot) = loaded {
            let _ = bot.tx.send(Msg::Stop);
            if let Some(t) = bot.thread.take() {
                let _ = t.join();
            }
        }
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

impl Drop for Runtime {
    fn drop(&mut self) {
        for id in self.loaded() {
            self.unload(&id);
        }
    }
}
