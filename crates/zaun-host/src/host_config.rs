//! What a [`Host`](crate::Host) needs to start, for the daemon and the embedded host alike.

use std::path::PathBuf;

use simplex_client::xftp::{XftpServer, preset_servers};
use zaun_community_engine::{AttachmentLimits, CreationPolicy, EngineConfig, VoiceConfig};
use zaun_community_protocol::command::object::IceServer;
use zaun_community_protocol::crypto::SecretKey;

use crate::budget::TEXT_BUDGET;
use crate::config::{BotsConfig, DEFAULT_MAX_CONNECTIONS, FileConfig, VoiceFile, is_turn};
use crate::error::HostError;
use crate::keys::keyfile;
use crate::keys::passphrase::Passphrase;
use crate::log::Level;

/// The SimpleX display name a new host store starts with.
pub const DEFAULT_DISPLAY_NAME: &str = "Zaun community host";

/// Everything a host needs. `Debug` redacts the key and the passphrase.
#[derive(Debug, Clone)]
pub struct HostConfig {
    /// Where `host.db` lives.
    pub data_dir: PathBuf,
    /// The host's own `simplex-client` store directory. The embedded host must point this at
    /// a directory of its own, never the user's personal chat store (ADR-0012).
    pub simplex_dir: PathBuf,
    /// The host signing key.
    pub host_key: SecretKey,
    /// The host secret file (`secret.key`, default `<data_dir>/secret.key`): loaded at
    /// start, made on the first start when missing. Invitation secrets and the sealing key
    /// of secrets at rest derive from it, never from [`HostConfig::host_key`].
    pub secret_key_file: PathBuf,
    /// The `simplex-client` store passphrase.
    pub passphrase: Passphrase,
    /// SMP relays. Empty means the official SimpleX servers: `simplex-client` falls back to
    /// its presets when no SMP relay is named (ADR-0015).
    pub smp_servers: Vec<String>,
    /// XFTP servers (may be empty).
    pub xftp_servers: Vec<String>,
    /// Soft cap on connections; address requests beyond it are rejected.
    pub max_connections: usize,
    /// Per-member in-flight window (32–64).
    pub in_flight_window: u32,
    /// Who may create communities on this host.
    pub creation: CreationPolicy,
    /// The SimpleX profile name a new store starts with.
    pub display_name: String,
    /// Log verbosity.
    pub log_level: Level,
    /// Attachment limits; `None` turns attachments off. They are on only when the SimpleX
    /// client has file servers too ([`HostConfig::file_servers`]).
    pub attachments: Option<AttachmentLimits>,
    /// Voice channels; `None` turns them off. `Debug` redacts TURN credentials.
    pub voice: Option<VoiceConfig>,
    /// The TURN credentials file (`[voice] ice_credentials_file`), re-read whenever
    /// `voice.join` hands ICE servers out so a rewritten file needs no restart. `None` hands
    /// out `voice`'s servers as they are.
    pub ice_credentials_file: Option<PathBuf>,
    /// The TURN shared-secret file (`[voice] turn_secret_file`): each `voice.join` gets
    /// credentials of its own, valid [`HostConfig::turn_credential_ttl_s`]. Never set with
    /// [`HostConfig::ice_credentials_file`].
    pub turn_secret_file: Option<PathBuf>,
    /// How long minted TURN credentials last, in seconds.
    pub turn_credential_ttl_s: u64,
    /// Bots (`[bots]`): the ceiling on every bot's grants.
    pub bots: BotsConfig,
}

/// The engine's voice configuration from `[voice]`, with the TURN credentials (if a file is
/// named) on every TURN URL. The host re-reads the file on each `voice.join`
/// ([`HostConfig::ice_credentials_file`]); these are the ones read at start.
///
/// # Errors
/// [`HostError`] when the credentials file is unsafe or malformed.
pub fn voice_config(file: &VoiceFile) -> Result<VoiceConfig, HostError> {
    let credentials = file
        .ice_credentials_file
        .as_deref()
        .map(crate::turn::ice_credentials::read)
        .transpose()?;
    let ice_servers = file
        .ice_servers
        .iter()
        .map(|url| {
            let creds = credentials.as_ref().filter(|_| is_turn(url));
            IceServer {
                urls: vec![url.clone()],
                username: creds.map(|c| c.username.clone()),
                credential: creds.map(|c| c.credential.clone()),
            }
        })
        .collect();
    Ok(VoiceConfig {
        mesh_max: file.mesh_max,
        ice_servers,
        ice_policy: file.ice_policy,
    })
}

impl HostConfig {
    /// A configuration with defaults: the store in `<data_dir>/simplex`, closed creation.
    #[must_use]
    pub fn new(
        data_dir: impl Into<PathBuf>,
        host_key: SecretKey,
        passphrase: Passphrase,
        smp_servers: Vec<String>,
    ) -> Self {
        let data_dir = data_dir.into();
        Self {
            simplex_dir: data_dir.join("simplex"),
            secret_key_file: data_dir.join("secret.key"),
            data_dir,
            host_key,
            passphrase,
            smp_servers,
            xftp_servers: Vec::new(),
            max_connections: DEFAULT_MAX_CONNECTIONS,
            in_flight_window: zaun_community_protocol::limits::IN_FLIGHT_DEFAULT,
            creation: CreationPolicy::Closed,
            display_name: DEFAULT_DISPLAY_NAME.to_owned(),
            log_level: Level::Info,
            attachments: Some(AttachmentLimits::default()),
            voice: Some(VoiceConfig::default()),
            ice_credentials_file: None,
            turn_secret_file: None,
            turn_credential_ttl_s: crate::config::TURN_CREDENTIAL_TTL_S,
            bots: BotsConfig::default(),
        }
    }

    /// The daemon's configuration: the host key from `[keys] host_key_file`, the passphrase
    /// as [`Passphrase::resolve`] finds it.
    ///
    /// # Errors
    /// [`HostError`] when the key or the passphrase is missing or unsafe.
    pub fn from_file(file: &FileConfig) -> Result<Self, HostError> {
        let layout = file.layout();
        let key = keyfile::load(&file.host_key_file)?;
        let (passphrase, _) = Passphrase::resolve(file)?;
        let mut config = Self::new(
            file.data_dir.clone(),
            key,
            passphrase,
            file.smp_servers.clone(),
        );
        config.simplex_dir = layout.simplex_dir();
        config.secret_key_file.clone_from(&file.secret_key_file);
        config.xftp_servers.clone_from(&file.xftp_servers);
        config.max_connections = file.max_connections;
        config.in_flight_window = file.in_flight_window;
        config.creation = file.creation.clone();
        config.log_level = file.log_level;
        config.attachments = file.attachments;
        config.voice = file.voice.as_ref().map(voice_config).transpose()?;
        config.ice_credentials_file = file
            .voice
            .as_ref()
            .and_then(|v| v.ice_credentials_file.clone());
        if let Some(v) = &file.voice {
            config.turn_secret_file.clone_from(&v.turn_secret_file);
            config.turn_credential_ttl_s = v.turn_credential_ttl_s;
        }
        config.bots = file.bots.clone();
        Ok(config)
    }

    /// The engine's configuration, with the text budget `simplex-client` allows.
    #[must_use]
    pub fn engine_config(&self) -> EngineConfig {
        let attachments = self.attachments.filter(|_| self.file_servers());
        EngineConfig {
            text_budget: TEXT_BUDGET,
            in_flight_window: self.in_flight_window,
            creation: self.creation.clone(),
            file_servers: match attachments {
                Some(_) => self.file_server_list(),
                None => Vec::new(),
            },
            attachments,
            voice: self.voice.clone(),
            bots: self
                .bots
                .enabled
                .then(|| crate::bots::convert::policy(&self.bots)),
            ..EngineConfig::default()
        }
    }

    /// The XFTP servers `simplex-client` downloads from, as members are told them: the
    /// named `xftp_servers`, else the official ones when no SMP server is named, else none
    /// (`simplex-client`'s own rule, `engine/files/config.rs` `servers_of`).
    #[must_use]
    pub fn file_server_list(&self) -> Vec<String> {
        let own: Vec<String> = self
            .xftp_servers
            .iter()
            .filter_map(|s| s.parse::<XftpServer>().ok())
            .map(|s| s.without_auth().to_string())
            .collect();
        if !own.is_empty() || !self.file_servers() {
            return own;
        }
        preset_servers().iter().map(ToString::to_string).collect()
    }

    /// Whether the SimpleX client has file servers: the official ones go with the official
    /// SMP servers (no `smp_servers`), and named SMP servers need named XFTP servers.
    #[must_use]
    pub fn file_servers(&self) -> bool {
        simplex_client::types::has_file_servers(&self.relays())
    }

    /// Every relay address for `simplex-client`: SMP first, then XFTP.
    #[must_use]
    pub fn relays(&self) -> Vec<String> {
        self.smp_servers
            .iter()
            .chain(&self.xftp_servers)
            .cloned()
            .collect()
    }

    /// Refuses relays that do not parse or carry a password, and a store in the data directory.
    pub(crate) fn validate(&self) -> Result<(), HostError> {
        crate::config::check_servers(&self.smp_servers, &self.xftp_servers)?;
        if self.max_connections == 0 {
            return Err(HostError::Invalid("max_connections must be at least 1"));
        }
        if self.simplex_dir == self.data_dir {
            return Err(HostError::Invalid(
                "the SimpleX store needs its own directory, not the data directory",
            ));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn config(smp: Vec<String>) -> HostConfig {
        let key = SecretKey::generate().unwrap();
        let passphrase = Passphrase::new("host-config-test-only".to_owned().into()).unwrap();
        HostConfig::new("/srv/zaun", key, passphrase, smp)
    }

    #[test]
    fn no_smp_server_hands_simplex_client_no_smp_relay_so_it_uses_its_presets() {
        // `simplex-client` uses its preset SMP servers exactly when no relay starts with
        // `smp://` (`ClientBuilder::relay`); an XFTP relay does not count as one.
        let mut c = config(Vec::new());
        c.xftp_servers =
            vec!["xftp://LcJUMfVhwD8yxjAiSaDzzGF3-kLG4Uh0Fl_ZIjrRwjI=@xftp.example.org".to_owned()];
        c.validate().unwrap();
        assert!(c.relays().iter().all(|r| !r.starts_with("smp://")));
    }

    #[test]
    fn named_smp_servers_are_the_only_smp_relays() {
        let smp = "smp://LcJUMfVhwD8yxjAiSaDzzGF3-kLG4Uh0Fl_ZIjrRwjI=@smp.example.org";
        let c = config(vec![smp.to_owned()]);
        c.validate().unwrap();
        assert_eq!(c.relays(), vec![smp.to_owned()]);
    }

    #[test]
    fn attachments_need_file_servers() {
        // The official SMP servers come with the official file servers.
        assert!(config(Vec::new()).engine_config().attachments.is_some());
        // Own SMP servers and no XFTP server: no file transfer, so no attachments.
        let smp = "smp://LcJUMfVhwD8yxjAiSaDzzGF3-kLG4Uh0Fl_ZIjrRwjI=@smp.example.org";
        let mut own = config(vec![smp.to_owned()]);
        assert!(own.engine_config().attachments.is_none());
        own.xftp_servers =
            vec!["xftp://LcJUMfVhwD8yxjAiSaDzzGF3-kLG4Uh0Fl_ZIjrRwjI=@xftp.example.org".to_owned()];
        assert!(own.engine_config().attachments.is_some());
        own.attachments = None;
        assert!(own.engine_config().attachments.is_none());
    }

    #[test]
    fn members_are_told_the_exact_file_servers_the_client_downloads_from() {
        // The official servers: all twelve presets, as their addresses parse back.
        let presets = config(Vec::new()).engine_config().file_servers;
        assert_eq!(presets.len(), preset_servers().len());
        let parsed: Vec<XftpServer> = presets.iter().map(|s| s.parse().unwrap()).collect();
        assert_eq!(parsed, preset_servers());
        // Named XFTP servers replace the presets, with or without named SMP servers.
        let xftp = "xftp://LcJUMfVhwD8yxjAiSaDzzGF3-kLG4Uh0Fl_ZIjrRwjI=@xftp.example.org:5443";
        let mut c = config(Vec::new());
        c.xftp_servers = vec![xftp.to_owned()];
        assert_eq!(c.engine_config().file_servers, vec![xftp.to_owned()]);
        let smp = "smp://LcJUMfVhwD8yxjAiSaDzzGF3-kLG4Uh0Fl_ZIjrRwjI=@smp.example.org";
        c.smp_servers = vec![smp.to_owned()];
        assert_eq!(c.engine_config().file_servers, vec![xftp.to_owned()]);
        // No file transfer, or attachments off: nothing is advertised.
        c.xftp_servers.clear();
        assert!(c.engine_config().file_servers.is_empty());
        let mut off = config(Vec::new());
        off.attachments = None;
        assert!(off.engine_config().file_servers.is_empty());
    }

    #[test]
    fn voice_hands_turn_servers_their_credentials_from_a_private_file() {
        use std::os::unix::fs::PermissionsExt;
        use zaun_community_protocol::command::object::IcePolicy;
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("turn.toml");
        crate::keys::private_file::create(&path, b"username = \"zaun\"\ncredential = \"s3cret\"\n")
            .unwrap();
        let file = VoiceFile {
            mesh_max: 6,
            ice_servers: vec![
                "stun:stun.example.net:3478".to_owned(),
                "turn:turn.example.net:3478".to_owned(),
            ],
            ice_policy: IcePolicy::Relay,
            ice_credentials_file: Some(path.clone()),
            turn_secret_file: None,
            turn_credential_ttl_s: crate::config::TURN_CREDENTIAL_TTL_S,
        };
        let v = voice_config(&file).unwrap();
        assert_eq!(v.mesh_max, 6);
        assert_eq!(v.ice_servers[0].username, None, "STUN gets no credentials");
        assert_eq!(v.ice_servers[1].username.as_deref(), Some("zaun"));
        assert_eq!(v.ice_servers[1].credential.as_deref(), Some("s3cret"));
        assert_eq!(v.policy(), IcePolicy::Relay);
        assert!(!format!("{v:?}").contains("s3cret"), "Debug redacts");
        let mut c = config(Vec::new());
        c.voice = Some(v);
        assert_eq!(c.engine_config().voice.unwrap().mesh_max, 6);

        // Readable by others: refused. Malformed: refused without echoing it.
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o644)).unwrap();
        assert!(matches!(
            voice_config(&file),
            Err(HostError::IceCredentials(_))
        ));
        let bad = dir.path().join("bad.toml");
        crate::keys::private_file::create(&bad, b"password = \"s3cret\"\n").unwrap();
        let file = VoiceFile {
            ice_credentials_file: Some(bad),
            ..file
        };
        let e = voice_config(&file).unwrap_err().to_string();
        assert!(!e.contains("s3cret"), "{e}");
    }
}
