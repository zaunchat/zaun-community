//! Configuration errors. None of them carries a value from the file, so a secret pasted into
//! the wrong place never reaches a log.

use std::path::PathBuf;

/// The configuration is unreadable or invalid.
#[derive(Debug, thiserror::Error)]
pub enum ConfigError {
    /// The file could not be read.
    #[error("cannot read {path}: {source}")]
    Read {
        /// The file.
        path: PathBuf,
        /// The cause.
        source: std::io::Error,
    },
    /// TOML syntax, a missing key, a wrong type or an unknown key (secrets are unknown keys).
    #[error("configuration line {line}: {message}")]
    Syntax {
        /// 1-based line of the problem (0 when unknown).
        line: usize,
        /// The parser's message, without the source snippet.
        message: String,
    },
    /// A server address does not parse.
    #[error("{field}[{index}] is not a valid server address ({why})")]
    BadServer {
        /// `smp_servers` or `xftp_servers`.
        field: &'static str,
        /// Position in the list.
        index: usize,
        /// What is wrong, without the value.
        why: &'static str,
    },
    /// A server address carries a password: a credential, which the file must not hold.
    #[error("{field}[{index}] carries a server password; credentials do not belong in the config")]
    ServerPassword {
        /// `smp_servers` or `xftp_servers`.
        field: &'static str,
        /// Position in the list.
        index: usize,
    },
    /// An ICE server URL is not `stun:`/`stuns:`/`turn:`/`turns:` `host[:port]`.
    #[error("voice.ice_servers[{index}] is not a valid ICE server URL ({why})")]
    BadIceServer {
        /// Position in the list.
        index: usize,
        /// What is wrong, without the value.
        why: &'static str,
    },
    /// An ICE server URL carries a username: credentials go in `ice_credentials_file`.
    #[error("voice.ice_servers[{0}] carries credentials; put them in ice_credentials_file")]
    IceCredentialInUrl(usize),
    /// Both `ice_credentials_file` and `turn_secret_file`: only one may say what TURN
    /// credentials clients get.
    #[error("voice.ice_credentials_file and voice.turn_secret_file are both set; keep one")]
    TwoTurnCredentialSources,
    /// `ice_policy = "relay"` with no TURN server listed.
    #[error("voice.ice_policy is relay but voice.ice_servers lists no turn: or turns: server")]
    RelayWithoutTurn,
    /// A `bots.local_network_allow_list` entry is not `host:port`.
    #[error("bots.local_network_allow_list[{0}] is not host:port (like 127.0.0.1:8787)")]
    BadBotLocalAddress(usize),
    /// A `bots.network_allow_list` entry is not a DNS name (optionally `*.` first).
    #[error("bots.network_allow_list[{0}] is not a host name (lower case, optionally *. first)")]
    BadBotHost(usize),
    /// `bots.http_proxy` is not `socks5h://host:port` or `http://host:port`.
    #[error("bots.http_proxy must be socks5h://host:port or http://host:port, without credentials")]
    BadBotProxy,
    /// `[limits.rules]` names a rule the host does not have.
    #[error(
        "limits.rules: {0} is not a rule (<scope>.<category>, quota.<scope> or host.connections)"
    )]
    UnknownRateRule(String),
    /// A number is out of range.
    #[error("{0} must be in {1}")]
    Range(&'static str, &'static str),
    /// `community_creation = "allow_list"` with no ids.
    #[error("community_creation is allow_list but creation_allow_list is empty")]
    AllowListEmpty,
    /// Ids listed while the policy is not `allow_list`.
    #[error("creation_allow_list is set but community_creation is not allow_list")]
    AllowListUnused,
    /// A community id is not 32 bytes of base64url.
    #[error("creation_allow_list[{0}] is not a community id (base64url, 32 bytes)")]
    BadCommunityId(usize),
    /// A `[[bots.registry]]` entry, or a registry setting of `[bots]`, is invalid.
    #[error("bots.registry[{index}]: {why}")]
    BadRegistry {
        /// Which entry.
        index: usize,
        /// What is wrong, without echoing a value.
        why: &'static str,
    },
    /// `bots.trusted_publishers[i]` is not a publisher key id.
    #[error("bots.trusted_publishers[{0}] is not a publisher key id (base64url, 43 characters)")]
    BadPublisher(usize),
    /// An `[update]` setting is invalid.
    #[error("{0}")]
    Update(&'static str),
    /// A setting needs another one.
    #[error("{0}")]
    Needs(&'static str),
}

impl ConfigError {
    /// A TOML error, keeping the message and line but dropping the quoted source line.
    pub(super) fn syntax(text: &str, e: &toml::de::Error) -> Self {
        let line = e.span().map_or(0, |span| {
            let end = span.start.min(text.len());
            text.as_bytes()[..end]
                .iter()
                .filter(|&&b| b == b'\n')
                .count()
                + 1
        });
        Self::Syntax {
            line,
            message: e.message().to_owned(),
        }
    }
}
