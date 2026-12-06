//! The engine contract (frozen for the host): a sans-IO state machine over [`Inbound`] events.
//!
//! The standalone host (`zaun-host`) and the embedded host run the same engine: an adapter
//! feeds transport events to [`Engine::handle`], calls [`Engine::tick`] whenever
//! [`Engine::next_deadline_ms`] passes (or at least every second), and performs the returned
//! [`Effects`]. The engine never blocks on I/O other than its own SQLite file.

use std::path::Path;
use std::sync::Arc;

use zaun_community_protocol::command::object::{IcePolicy, IceServer};
use zaun_community_protocol::ids::{HostId, Incarnation};
use zaun_community_protocol::keys::PublicKey;
use zaun_community_protocol::limits;

use crate::HostKeys;
use crate::clock::Clock;
use crate::conn::ConnTable;
use crate::db::DbError;
use crate::repo::connections;
use crate::service::HostInfo;
use crate::transport::{Effects, Inbound};

/// Operator configuration (`hosting.md`). Defaults follow the specification.
#[derive(Debug, Clone)]
pub struct EngineConfig {
    /// Largest text per transport message, in UTF-8 bytes (from the transport).
    pub text_budget: usize,
    /// Per-member in-flight window in transport messages (32–64, §10.5).
    pub in_flight_window: u32,
    /// Milliseconds an unbound connection may stay before it is closed (§12).
    pub unbound_deadline_ms: u64,
    /// Whether this host accepts `community.create` from any connection (`open`) or only
    /// from owners whose genesis root keys are listed (`allow_list`).
    pub creation: CreationPolicy,
    /// Attachment limits, or `None` when the transport has no file server: then
    /// `attachment.upload` answers `UNSUPPORTED_FEATURE`.
    pub attachments: Option<AttachmentLimits>,
    /// The XFTP servers the transport downloads uploads from, as `xftp://` addresses. They
    /// go to members in `session.welcome.attachments` so their clients upload there.
    pub file_servers: Vec<String>,
    /// Voice channels, or `None` when the operator turned them off: then `voice.join`
    /// answers `UNSUPPORTED_FEATURE`.
    pub voice: Option<VoiceConfig>,
    /// Bots (ADR-0019), or `None` when the operator turned them off: then `bot.*` answers
    /// `UNSUPPORTED_FEATURE{feature:"bots"}` and no hosted bot loads.
    pub bots: Option<crate::bot_policy::BotPolicy>,
}

/// What voice channels use (`hosting.md`, "Voice"). The host relays signalling and keys;
/// media goes between the participants, through the ICE servers listed here.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VoiceConfig {
    /// Most participants in one voice channel (2 to `VOICE_MESH_MAX`): every participant
    /// sends its audio to every other one.
    pub mesh_max: u32,
    /// STUN and TURN servers handed to clients in `voice.join`.
    pub ice_servers: Vec<IceServer>,
    /// `relay` or `all` when a TURN server is listed; [`VoiceConfig::policy`] answers
    /// `direct` whenever none is.
    pub ice_policy: IcePolicy,
}

impl Default for VoiceConfig {
    fn default() -> Self {
        Self {
            mesh_max: 8,
            ice_servers: Vec::new(),
            ice_policy: IcePolicy::Relay,
        }
    }
}

impl VoiceConfig {
    /// Whether any listed server is a TURN relay.
    #[must_use]
    pub fn has_turn(&self) -> bool {
        self.ice_servers.iter().any(is_turn)
    }

    /// The ICE servers to hand out now: with `fresh` credentials, when the host has them, on
    /// every TURN server.
    pub(crate) fn ice_servers_with(&self, fresh: Option<(String, String)>) -> Vec<IceServer> {
        let mut servers = self.ice_servers.clone();
        if let Some((username, credential)) = fresh {
            for s in servers.iter_mut().filter(|s| is_turn(s)) {
                s.username = Some(username.clone());
                s.credential = Some(credential.clone());
            }
        }
        servers
    }

    /// The policy clients are told: `direct` without a TURN server, whatever was asked.
    #[must_use]
    pub fn policy(&self) -> IcePolicy {
        if self.has_turn() {
            self.ice_policy
        } else {
            IcePolicy::Direct
        }
    }
}

/// Whether `server` lists a `turn:` or `turns:` URL.
fn is_turn(server: &IceServer) -> bool {
    server
        .urls
        .iter()
        .any(|u| u.starts_with("turn:") || u.starts_with("turns:"))
}

/// TURN credentials that change while the host runs: a hosted TURN service's expire, and a
/// timer rewrites them; or the host mints short-lived ones per join from a secret it shares
/// with its TURN server. `voice.join` asks for them each time it hands ICE servers out. The
/// engine does no file I/O itself; the host provides this.
pub trait IceCredentialSource: Send {
    /// The username and credential for every TURN server now, or `None` to hand the servers
    /// out as configured.
    fn current(&self) -> Option<(String, String)>;
}

/// The engine's [`IceCredentialSource`], if the host set one.
#[derive(Default)]
pub struct IceCredentialSlot(pub Option<Box<dyn IceCredentialSource>>);

impl IceCredentialSlot {
    /// The source's credentials now, if a source is set and has some.
    #[must_use]
    pub fn current(&self) -> Option<(String, String)> {
        self.0.as_ref().and_then(|s| s.current())
    }
}

impl std::fmt::Debug for IceCredentialSlot {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(if self.0.is_some() {
            "IceCredentialSlot(set)"
        } else {
            "IceCredentialSlot(none)"
        })
    }
}

/// What attachments may cost the host (`hosting.md`, "Attachments").
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AttachmentLimits {
    /// Largest attachment, in bytes (at most 1 GiB).
    pub max_bytes: u64,
    /// Bytes one community may hold, uploads in progress included.
    pub community_bytes: u64,
    /// Transfers at once, host-wide: uploads not yet stored plus downloads being sent.
    pub transfers: u64,
    /// Downloads at once per member.
    pub member_downloads: u64,
    /// How long the host waits for a declared upload's file, in milliseconds.
    pub upload_window_ms: u64,
    /// How long a stored upload may stay on no message, in milliseconds.
    pub attach_window_ms: u64,
}

impl Default for AttachmentLimits {
    fn default() -> Self {
        Self {
            max_bytes: 25 * 1024 * 1024,
            community_bytes: 2 * 1024 * 1024 * 1024,
            transfers: 8,
            member_downloads: 2,
            upload_window_ms: 15 * 60_000,
            attach_window_ms: 24 * 3_600_000,
        }
    }
}

/// Who may create communities.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CreationPolicy {
    /// Nobody: the host only serves communities it already has.
    Closed,
    /// Owners whose `CommunityId` (genesis root key hash) is listed.
    AllowList(Vec<zaun_community_protocol::ids::CommunityId>),
    /// Anyone (rate-limited).
    Open,
}

impl Default for EngineConfig {
    fn default() -> Self {
        Self {
            // zaun-host's budget, measured against simplex-client's encoder (bytes as written
            // inside a JSON string, `framing::escaped_len`).
            text_budget: 13_124,
            in_flight_window: limits::IN_FLIGHT_DEFAULT,
            unbound_deadline_ms: limits::UNBOUND_DEADLINE_MS,
            creation: CreationPolicy::Closed,
            attachments: None,
            file_servers: Vec::new(),
            voice: None,
            bots: None,
        }
    }
}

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
        // Migration 0015: redact the stored events of messages deleted or edited before it.
        let skipped = db
            .transaction(|tx| crate::repo::message_events::backfill(tx))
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
        };
        crate::repo::attachments::reset_sends(db.conn()).map_err(|e| EngineError::Db(e.into()))?;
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
        })
    }

    /// Where `voice.join` reads the TURN credentials from each time it hands ICE servers out,
    /// in place of the ones in [`VoiceConfig::ice_servers`].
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
        self.expire_attachments(now);
        self.drain_trash(&mut out);
        self.distribute(now, &mut out);
        out
    }

    /// When [`Engine::tick`] should next run, in clock milliseconds, if earlier than 1 s.
    #[must_use]
    pub fn next_deadline_ms(&self) -> Option<u64> {
        self.earliest_timer()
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
