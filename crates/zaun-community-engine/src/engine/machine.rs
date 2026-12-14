//! The engine itself: its state, opening it, and the two entry points `handle` and `tick`.

use std::path::Path;
use std::sync::Arc;

use zaun_community_protocol::ids::{HostId, Incarnation};
use zaun_community_protocol::keys::PublicKey;
use zaun_community_protocol::limits;

use crate::HostKeys;
use crate::clock::Clock;
use crate::conn::ConnTable;
use crate::db::DbError;
use crate::engine::config::{EngineConfig, IceCredentialSlot, IceCredentialSource};
use crate::repo::connections;
use crate::service::HostInfo;
use crate::transport::{Effects, Inbound};

/// Opening the engine failed.
#[derive(Debug, thiserror::Error)]
pub enum EngineError {
    /// The database could not be opened or migrated.
    #[error(transparent)]
    Db(#[from] DbError),
    /// A stored value is invalid (corruption or a bug).
    #[error("corrupt state: {0}")]
    Corrupt(String),
}

/// Most internal-error notes kept for [`Engine::take_diagnostics`].
const DIAGNOSTICS_MAX: usize = 256;

/// The community authority for every community this host operates.
pub struct Engine {
    pub(crate) host: HostInfo,
    pub(crate) config: EngineConfig,
    pub(crate) clock: Arc<dyn Clock>,
    pub(crate) db: crate::db::Writer,
    pub(crate) conns: ConnTable,
    pub(crate) diagnostics: Vec<String>,
    pub(crate) next_sweep_ms: u64,
    pub(crate) guard: crate::pipeline::Guard,
    pub(crate) pushes: crate::distrib::Pushes,
    pub(crate) work: crate::engine::Work,
}

impl std::fmt::Debug for Engine {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Engine")
            .field("host_id", &self.host.id)
            .finish_non_exhaustive()
    }
}

impl Engine {
    /// Opens (or creates) the host database at `db_path` and restores state, as the host
    /// `keys` name (the signing key and the host secret, `secret.key`).
    ///
    /// # Errors
    /// [`EngineError`] when the database cannot be opened or holds invalid state, also
    /// [`DbError::SecretKeyMismatch`] for a host secret other than the one `host.db` knows.
    pub fn open(
        db_path: &Path,
        keys: HostKeys,
        config: EngineConfig,
        clock: Arc<dyn Clock>,
    ) -> Result<Self, EngineError> {
        let mut db = crate::db::Writer::open(db_path)?;
        let search = crate::db::budget::Budget::new(Arc::clone(&clock));
        db.watch(&search)?;
        // Migration 0015: redact the stored events of messages deleted or edited before it.
        let skipped = db
            .transaction(|tx| crate::repo::messages::events::backfill(tx))
            .map_err(|e| EngineError::Db(e.into()))?;
        let diagnostics = match skipped {
            Some(n) if n > 0 => vec![format!(
                "migration 0015: {n} message(s) whose row does not decode keep their event text"
            )],
            _ => Vec::new(),
        };
        let HostKeys {
            host: host_key,
            secret,
        } = keys;
        db.seal_secrets(&host_key, &secret)?;
        let incarnation = db.transaction(|tx| crate::db::incarnation::load_or_create(tx))?;
        let public = host_key.public_key();
        let id = zaun_community_protocol::crypto::host_id(&public);
        let window = config
            .in_flight_window
            .clamp(limits::IN_FLIGHT_MIN, limits::IN_FLIGHT_MAX);
        let host = HostInfo {
            key: host_key,
            secret,
            incarnation,
            public,
            id,
            text_budget: config.text_budget,
            window,
            creation: config.creation.clone(),
            attachments: config.attachments.map(|mut a| {
                a.max_bytes = a.max_bytes.min(limits::ATTACHMENT_SIZE_MAX);
                a
            }),
            file_servers: config.file_servers.clone(),
            relay_check: config.relay_check,
            voice: config.voice.clone().map(|mut v| {
                v.mesh_max = v.mesh_max.clamp(2, limits::VOICE_MESH_MAX);
                v.ice_servers.truncate(limits::ICE_SERVERS_MAX);
                v
            }),
            bots: config.bots.clone(),
            packages: crate::bot_policy::PackageSlot::default(),
            ice_credentials: IceCredentialSlot::default(),
            sources: crate::bot_source::SourceSlot::default(),
            presences: std::cell::RefCell::default(),
            reviews: std::cell::RefCell::default(),
            automod: std::cell::RefCell::default(),
            expressions: config.expressions.map(|mut e| {
                e.max_emojis = e
                    .max_emojis
                    .min(zaun_community_protocol::expression::EMOJIS_MAX);
                e.max_stickers = e
                    .max_stickers
                    .min(zaun_community_protocol::expression::STICKERS_MAX);
                e
            }),
            expression_store: crate::expression_store::ExpressionSlot::default(),
            search,
            search_limits: crate::db::budget::Limits::default(),
            rate: std::cell::RefCell::default(),
        };
        crate::repo::attachments::reset_sends(db.conn()).map_err(|e| EngineError::Db(e.into()))?;
        crate::repo::attachments::reset_keeps(db.conn()).map_err(|e| EngineError::Db(e.into()))?;
        // Every voice stay ended with the previous process (specification §8.12).
        crate::repo::voice::clear(db.conn()).map_err(|e| EngineError::Db(e.into()))?;
        let rows = connections::all(db.conn()).map_err(|e| EngineError::Db(e.into()))?;
        let conns = ConnTable::restore(rows, window);
        let next_sweep_ms = clock.now_ms();
        Ok(Self {
            host,
            config,
            clock,
            db,
            conns,
            diagnostics,
            next_sweep_ms,
            guard: crate::pipeline::Guard::default(),
            pushes: crate::distrib::Pushes::default(),
            work: crate::engine::Work::default(),
        })
    }

    /// What one `message.search` may spend before it answers `QUERY_TIMEOUT`
    /// ([`crate::db::budget`]); the defaults suit a host of a million messages.
    pub fn set_search_budget(&mut self, limits: crate::db::budget::Limits) {
        self.host.search_limits = limits;
    }

    /// Where `voice.join` reads the TURN credentials from each time it hands ICE servers out,
    /// in place of the ones in [`VoiceConfig::ice_servers`](crate::VoiceConfig::ice_servers).
    pub fn set_ice_credentials(&mut self, source: Box<dyn IceCredentialSource>) {
        self.host.ice_credentials.0 = Some(source);
    }

    /// This host's id.
    #[must_use]
    pub fn host_id(&self) -> HostId {
        self.host.id
    }

    /// This host's public key.
    #[must_use]
    pub fn host_public_key(&self) -> &PublicKey {
        &self.host.public
    }

    /// The host database's incarnation, sent in every welcome (§6.3).
    #[must_use]
    pub const fn incarnation(&self) -> Incarnation {
        self.host.incarnation
    }

    /// Makes and stores a new incarnation (after `zaun-host import`): every client drops its
    /// cursors at its next welcome and resyncs.
    ///
    /// # Errors
    /// [`DbError`] when it cannot be stored.
    pub fn regenerate_incarnation(&mut self) -> Result<Incarnation, DbError> {
        let fresh = self
            .db
            .transaction(|tx| crate::db::incarnation::regenerate(tx))?;
        self.host.incarnation = fresh;
        Ok(fresh)
    }

    /// Processes one transport event.
    pub fn handle(&mut self, input: Inbound) -> Effects {
        let mut out = Effects::default();
        let now = self.clock.now_ms();
        match input {
            Inbound::Opened(tref) => self.on_opened(&tref, now, &mut out),
            Inbound::Text(tref, text) => self.on_text(&tref, &text, now, &mut out),
            Inbound::Closed(tref) => self.on_closed(&tref, now, &mut out),
            Inbound::PostQuantum(tref, on) => self.on_post_quantum(&tref, on, now, &mut out),
            Inbound::FileOffered {
                from,
                offer,
                caption,
                size,
            } => self.on_file_offered(&from, offer, &caption, size, &mut out),
            Inbound::FileReceived {
                file,
                size,
                sha3_256,
            } => self.on_file_received(file, size, &sha3_256, now, &mut out),
            Inbound::FileFailed { file, reason } => self.on_file_failed(file, reason, now),
            Inbound::FileSent { to, file } => self.on_file_sent(&to, file),
            Inbound::RelayGone(file) => self.on_relay_gone(file, now, &mut out),
            Inbound::ReviewVerdict {
                review_id,
                bot_id,
                verdict,
            } => self.on_review_verdict(review_id, bot_id, verdict, now, &mut out),
        }
        self.drain_trash(&mut out);
        self.distribute(now, &mut out);
        out
    }

    /// Runs timers (deadlines, expiries, retention) and drains the outbox within flow control.
    pub fn tick(&mut self) -> Effects {
        let now = self.clock.now_ms();
        let mut out = Effects::default();
        self.run_timers(now, &mut out);
        self.expire_attachments(now, &mut out);
        self.drain_trash(&mut out);
        self.distribute(now, &mut out);
        out
    }

    /// Sends every push held for a busy connection (`push.hold`, §10.5) now, for a host that
    /// stops: what the engine queued goes out with the effects already made.
    pub fn flush_held(&mut self) -> Effects {
        let now = self.clock.now_ms();
        let mut out = Effects::default();
        let held: Vec<_> = self
            .conns
            .iter_mut_unmarked()
            .filter(|c| c.flow.holding())
            .map(|c| {
                c.flow.release_held();
                c.tref.clone()
            })
            .collect();
        for tref in &held {
            self.conns.touch(tref);
        }
        self.settle(now, &mut out);
        out
    }

    /// When [`Engine::tick`] should next run, in clock milliseconds, if earlier than 1 s.
    #[must_use]
    pub fn next_deadline_ms(&self) -> Option<u64> {
        self.earliest_timer()
    }

    /// The per-connection work done since the engine opened.
    #[must_use]
    pub const fn work(&self) -> crate::engine::Work {
        self.work
    }

    /// Takes the notes of internal failures answered `INTERNAL` (§11: details stay on the
    /// host), for the host's log.
    pub fn take_diagnostics(&mut self) -> Vec<String> {
        std::mem::take(&mut self.diagnostics)
    }

    /// Records an internal failure for [`Engine::take_diagnostics`].
    pub(crate) fn note(&mut self, what: impl Into<String>) {
        if self.diagnostics.len() < DIAGNOSTICS_MAX {
            self.diagnostics.push(what.into());
        }
    }
}
