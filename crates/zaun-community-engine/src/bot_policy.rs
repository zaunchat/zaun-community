//! What the operator allows bots (ADR-0019, `hosting.md` `[bots]`), and the effects that ask
//! the adapter's bot runtime to load or stop a hosted bot.

use std::fmt;
use std::sync::Arc;

use zaun_community_protocol::command::object::{Grants, ManifestLimits};
use zaun_community_protocol::ids::{BotId, CommunityId, MemberId, PublisherId};

/// Which packages the operator lets in (`[bots] install_policy`), for every install and
/// update, from the operator and over the protocol.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum InstallPolicy {
    /// Any package that passes the host's checks.
    #[default]
    Any,
    /// Only a package a verified, unexpired catalog of a configured registry lists: its source
    /// is not `direct`.
    Registries,
    /// Only a package signed by one of these publisher keys.
    Publishers(Vec<PublisherId>),
}

/// The operator's ceiling: the owner can grant a bot less, never more.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BotPolicy {
    /// The community owner may install, update and grant over the protocol.
    pub allow_remote_install: bool,
    /// Packages with an all-zero signature load (development only).
    pub allow_unsigned: bool,
    /// Bots per community (≤ 50).
    pub max_bots: usize,
    /// The most any bot may be granted: permission bits, capabilities, network hosts (a host
    /// is allowed when it equals one of `ceiling.capabilities.network`, or when that list is
    /// empty and `any_network` is set), storage.
    pub ceiling: Grants,
    /// Any network host may be granted (the operator set `allow_network` with an empty list).
    pub any_network: bool,
    /// Limits every bot runs under, whatever its manifest asks.
    pub limits: ManifestLimits,
    /// Which packages may be installed or updated to.
    pub install: InstallPolicy,
    /// How long one review bot has for its verdict on a held post or edit, ms (`[bots]
    /// review_timeout_ms`, within `limits::REVIEW_TIMEOUT_MS`).
    pub review_timeout_ms: u64,
}

impl Default for BotPolicy {
    fn default() -> Self {
        use zaun_community_protocol::bits::Permissions;
        use zaun_community_protocol::command::object::Capabilities;
        Self {
            allow_remote_install: true,
            allow_unsigned: false,
            max_bots: 20,
            ceiling: Grants {
                permissions: Permissions::KNOWN,
                capabilities: Capabilities {
                    message_content: true,
                    members: true,
                    presence: true,
                    timers: true,
                    attachments: true,
                    voice: true,
                    dms: true,
                    review: true,
                    storage_bytes: 64 << 20,
                    network: Vec::new(),
                    local_network: Vec::new(),
                },
            },
            any_network: false,
            limits: ManifestLimits {
                memory_bytes: Some(64 << 20),
                cpu_ms: Some(500),
            },
            install: InstallPolicy::Any,
            review_timeout_ms: zaun_community_protocol::limits::REVIEW_TIMEOUT_DEFAULT_MS,
        }
    }
}

impl BotPolicy {
    /// `grants` capped by the ceiling (network hosts outside it are dropped).
    #[must_use]
    pub fn cap(&self, grants: &Grants) -> Grants {
        let mut capped = grants.intersect(&self.ceiling);
        if self.any_network {
            capped
                .capabilities
                .network
                .clone_from(&grants.capabilities.network);
        }
        capped
    }

    /// Whether `grants` stays within the ceiling.
    #[must_use]
    pub fn allows(&self, grants: &Grants) -> bool {
        self.cap(grants) == *grants
    }
}

/// The grants a bot has now: its stored grants within the operator's current ceiling, or as
/// stored when bots are off. The ceiling applies when grants are read, not only when they are
/// granted, so lowering `[bots]` limits takes effect for bots already installed or imported,
/// and raising them again restores what the owner granted.
#[must_use]
pub fn effective(policy: Option<&BotPolicy>, grants: &Grants) -> Grants {
    policy.map_or_else(|| grants.clone(), |p| p.cap(grants))
}

/// A WebAssembly component's bytes, shared without copying; `Debug` shows only the length.
#[derive(Clone, PartialEq, Eq)]
pub struct ComponentBytes(pub Arc<[u8]>);

impl fmt::Debug for ComponentBytes {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "ComponentBytes({} bytes)", self.0.len())
    }
}

/// Everything the bot runtime needs to run one hosted bot.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BotLoad {
    /// The community.
    pub community: CommunityId,
    /// The installation; its connection is `bot:<bot_id>`.
    pub bot_id: BotId,
    /// Its member.
    pub member_id: MemberId,
    /// From the package.
    pub app_id: String,
    /// The component to run.
    pub component: ComponentBytes,
    /// Effective grants.
    pub grants: Grants,
    /// Limits after the operator's ceiling.
    pub limits: ManifestLimits,
    /// Event types to deliver.
    pub events: Vec<String>,
    /// The bot member's secret, when it may join voice (ADR-0020): it signs the bot's voice
    /// key packages and sender keys, nothing else.
    pub voice_key: Option<VoiceKey>,
    /// Its configuration: every declared key with the owner's value or its default.
    pub config: ConfigValues,
    /// The head of its member stream when loaded: a session with no saved cursors starts
    /// there, so nothing from before is delivered to the bot as new.
    pub member_head: u64,
}

/// A bot's configuration values. `Debug` shows only the keys: a value may be secret.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct ConfigValues(pub Vec<(String, String)>);

impl fmt::Debug for ConfigValues {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_list()
            .entries(self.0.iter().map(|(k, _)| k))
            .finish()
    }
}

/// A hosted bot's member secret, for its voice stays only. `Debug` shows nothing of it.
#[derive(Clone)]
pub struct VoiceKey(pub Arc<zaun_community_protocol::crypto::SecretKey>);

impl fmt::Debug for VoiceKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("VoiceKey(..)")
    }
}

/// Keys compare by their public halves: a secret is never read for a comparison (which would
/// not run in constant time), and a public key names its secret.
impl PartialEq for VoiceKey {
    fn eq(&self, other: &Self) -> bool {
        self.0.public_key() == other.0.public_key()
    }
}

impl Eq for VoiceKey {}

/// An engine decision about a hosted bot that the adapter's runtime carries out.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BotEffect {
    /// Start the bot, or replace its running instance (update, new grants).
    Load(Box<BotLoad>),
    /// Stop it (disabled, removed, crashed).
    Unload {
        /// The bot.
        bot_id: BotId,
    },
    /// It was removed with `delete_data`: delete its storage once it has stopped.
    DeleteData {
        /// The bot.
        bot_id: BotId,
    },
    /// Review a held post or edit (§8.13 "Review"): call the bot's `on-review` and report
    /// its verdict as [`crate::transport::Inbound::ReviewVerdict`] with this `review_id`, or
    /// [`crate::review::Verdict::Unavailable`] at once when the bot cannot take it.
    Review {
        /// The bot.
        bot_id: BotId,
        /// The engine's id of the held item.
        review_id: u64,
        /// What it holds.
        item: Box<crate::review::ReviewItem>,
    },
    /// Its configuration changed while it runs.
    Config {
        /// The bot.
        bot_id: BotId,
        /// Every declared key with its value, as at load.
        config: ConfigValues,
    },
}

/// The transport reference of a hosted bot's local connection.
#[must_use]
pub fn bot_ref(bot: BotId) -> String {
    format!("{}{}", BOT_REF_PREFIX, bot.to_b64())
}

/// Prefix of hosted bots' local connections. Only the host's own runtime opens these; a
/// SimpleX adapter's references are numbers.
pub const BOT_REF_PREFIX: &str = "bot:";

/// Reads the bytes of a stored attachment for `bot.install` and `bot.update`. The engine does
/// no file I/O itself; the host provides this over its attachment folder.
pub trait PackageFiles: Send {
    /// The bytes of `file`, or `None` when they cannot be read.
    fn read(&self, file: crate::transport::FileRef) -> Option<Vec<u8>>;
}

/// The engine's [`PackageFiles`], if the host set one.
#[derive(Default)]
pub struct PackageSlot(pub Option<Box<dyn PackageFiles>>);

impl fmt::Debug for PackageSlot {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(if self.0.is_some() {
            "PackageSlot(set)"
        } else {
            "PackageSlot(none)"
        })
    }
}
