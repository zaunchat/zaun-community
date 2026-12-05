//! `[voice]` (`hosting.md`, "Voice"): the participant cap and the ICE servers handed to
//! clients. TURN credentials never go in this file: `ice_credentials_file` names a separate
//! file with mode 0600 holding one username and credential (rewritten by a timer for a
//! hosted TURN service), or `turn_secret_file` the secret shared with a coturn-style server
//! (`use-auth-secret`), from which each `voice.join` gets credentials of its own.

use std::path::PathBuf;

use serde::Deserialize;
use zaun_community_protocol::command::object::IcePolicy;
use zaun_community_protocol::limits::{ICE_FIELD_MAX, ICE_SERVERS_MAX, VOICE_MESH_MAX};

use super::ConfigError;

/// `[voice]` as written.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub(super) struct RawVoice {
    enabled: bool,
    mesh_max: u32,
    ice_servers: Vec<String>,
    ice_policy: Option<RawPolicy>,
    ice_credentials_file: Option<PathBuf>,
    turn_secret_file: Option<PathBuf>,
    turn_credential_ttl_s: u64,
}

/// How long minted TURN credentials last by default: 6 h, longer than most stays. Past it the
/// TURN server refuses the stay new allocations (one per participant who joins later) and may
/// refuse refreshes; the stay then ends, and a hosted bot's joins again.
pub const TURN_CREDENTIAL_TTL_S: u64 = 21_600;
/// The shortest and longest `turn_credential_ttl_s`: a minute to a week.
const TURN_CREDENTIAL_TTL_RANGE: (u64, u64) = (60, 604_800);

#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(rename_all = "snake_case")]
enum RawPolicy {
    Relay,
    All,
}

impl Default for RawVoice {
    fn default() -> Self {
        Self {
            enabled: true,
            mesh_max: 8,
            ice_servers: Vec::new(),
            ice_policy: None,
            ice_credentials_file: None,
            turn_secret_file: None,
            turn_credential_ttl_s: TURN_CREDENTIAL_TTL_S,
        }
    }
}

/// A validated `[voice]`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VoiceFile {
    /// Most participants in one voice channel.
    pub mesh_max: u32,
    /// `stun:`, `stuns:`, `turn:` or `turns:` URLs, without credentials.
    pub ice_servers: Vec<String>,
    /// `relay` or `all`; clients are told `direct` when no TURN server is listed.
    pub ice_policy: IcePolicy,
    /// The TURN username and credential file (mode 0600), if any.
    pub ice_credentials_file: Option<PathBuf>,
    /// The secret shared with the TURN server (mode 0600), if any: each `voice.join` gets
    /// credentials of its own (the TURN REST API, coturn's `use-auth-secret`). Never set
    /// with `ice_credentials_file`.
    pub turn_secret_file: Option<PathBuf>,
    /// How long those credentials last, in seconds.
    pub turn_credential_ttl_s: u64,
}

/// Whether `url` names a TURN relay.
pub(crate) fn is_turn(url: &str) -> bool {
    url.starts_with("turn:") || url.starts_with("turns:")
}

fn check_url(index: usize, url: &str) -> Result<(), ConfigError> {
    let bad = |why| ConfigError::BadIceServer { index, why };
    let rest = ["stun:", "stuns:", "turn:", "turns:"]
        .iter()
        .find_map(|s| url.strip_prefix(s))
        .ok_or_else(|| bad("expected stun:, stuns:, turn: or turns:"))?;
    if url.len() > ICE_FIELD_MAX {
        return Err(bad("longer than 256 bytes"));
    }
    if rest.is_empty() || !url.bytes().all(|b| b.is_ascii_graphic()) {
        return Err(bad("expected host[:port][?transport=udp|tcp]"));
    }
    if rest.starts_with("//") {
        return Err(bad("write stun:host:port, without //"));
    }
    if rest.contains('@') {
        return Err(ConfigError::IceCredentialInUrl(index));
    }
    Ok(())
}

impl RawVoice {
    /// The validated section; `None` when `enabled = false`.
    pub(super) fn check(self) -> Result<Option<VoiceFile>, ConfigError> {
        if !(2..=VOICE_MESH_MAX).contains(&self.mesh_max) {
            return Err(ConfigError::Range("voice.mesh_max", "2..=10"));
        }
        if self.ice_servers.len() > ICE_SERVERS_MAX {
            return Err(ConfigError::Range("voice.ice_servers", "at most 8 entries"));
        }
        for (i, url) in self.ice_servers.iter().enumerate() {
            check_url(i, url)?;
        }
        if self.ice_credentials_file.is_some() && self.turn_secret_file.is_some() {
            return Err(ConfigError::TwoTurnCredentialSources);
        }
        let (low, high) = TURN_CREDENTIAL_TTL_RANGE;
        if !(low..=high).contains(&self.turn_credential_ttl_s) {
            return Err(ConfigError::Range(
                "voice.turn_credential_ttl_s",
                "60..=604800",
            ));
        }
        let turn = self.ice_servers.iter().any(|u| is_turn(u));
        let ice_policy = match self.ice_policy {
            Some(RawPolicy::Relay) if !turn => return Err(ConfigError::RelayWithoutTurn),
            Some(RawPolicy::Relay) | None => IcePolicy::Relay,
            Some(RawPolicy::All) => IcePolicy::All,
        };
        Ok(self.enabled.then_some(VoiceFile {
            mesh_max: self.mesh_max,
            ice_servers: self.ice_servers,
            ice_policy,
            ice_credentials_file: self.ice_credentials_file,
            turn_secret_file: self.turn_secret_file,
            turn_credential_ttl_s: self.turn_credential_ttl_s,
        }))
    }
}

/// The TURN credentials file: `username = "…"` and `credential = "…"`.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct IceCredentials {
    pub(crate) username: String,
    pub(crate) credential: String,
}

impl std::fmt::Debug for IceCredentials {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("IceCredentials(<redacted>)")
    }
}

impl IceCredentials {
    /// Parses the file's text; the error never repeats it.
    pub(crate) fn parse(text: &str) -> Option<Self> {
        let c: Self = toml::from_str(text).ok()?;
        let fits = |s: &str| !s.is_empty() && s.len() <= ICE_FIELD_MAX;
        (fits(&c.username) && fits(&c.credential)).then_some(c)
    }
}
