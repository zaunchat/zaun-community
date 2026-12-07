//! What the host configures: the engine, voice and ICE credentials, attachment limits and who
//! may create communities.

use zaun_community_protocol::command::object::{IcePolicy, IceServer};
use zaun_community_protocol::limits;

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
    /// Reads a relay-only upload's sender description; `None` refuses relay-only uploads
    /// (`UNSUPPORTED_FEATURE{feature:"attachments"}`).
    pub relay_check: Option<crate::RelayCheck>,
    /// Voice channels, or `None` when the operator turned them off: then `voice.join`
    /// answers `UNSUPPORTED_FEATURE`.
    pub voice: Option<VoiceConfig>,
    /// Bots (ADR-0019), or `None` when the operator turned them off: then `bot.*` answers
    /// `UNSUPPORTED_FEATURE{feature:"bots"}` and no hosted bot loads.
    pub bots: Option<crate::bot_policy::BotPolicy>,
    /// Custom emoji and stickers (§8.16), or `None` when the operator turned them off: then
    /// `expression.*` answers `UNSUPPORTED_FEATURE{feature:"expressions"}`.
    pub expressions: Option<crate::expression_store::ExpressionLimits>,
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
    /// Whether the host keeps files at all (`[attachments] keep`); `false` refuses keeping
    /// with `FORBIDDEN{reason:"no_storage"}`.
    pub keep: bool,
    /// How long a relay-only attachment is served after its upload, ms: the file servers'
    /// retention less the time a reader needs to fetch it.
    pub relay_ttl_ms: u64,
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
            keep: true,
            // The servers keep a file 48 h; the last 2 h are left for readers to fetch it.
            relay_ttl_ms: 46 * 3_600_000,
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
            relay_check: None,
            voice: None,
            bots: None,
            expressions: Some(crate::expression_store::ExpressionLimits::default()),
        }
    }
}
