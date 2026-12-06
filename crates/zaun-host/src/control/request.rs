//! [`BotRequest`]: one operator request, as it travels on the control socket.

use serde::{Deserialize, Serialize};

/// Longest request or response line, bytes.
pub const MAX_LINE: u64 = 1 << 20;

/// One operator request about bots. Communities and bots are named by their base64url ids
/// (a bot also by its `app_id`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum BotRequest {
    /// Read and verify a package (a file path on the host, or an `https://` URL the host
    /// fetches) and answer `{manifest, publisher, signed, sha3}` without installing it.
    Inspect {
        /// The package source.
        source: String,
    },
    /// Install a package into a community.
    Install {
        /// The community id.
        community: String,
        /// The package source, as in `inspect`.
        source: String,
        /// Grants to give, by name (`--grant`); `None`: everything the manifest asks for,
        /// within the operator's ceiling.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        grant: Option<Vec<String>>,
    },
    /// List installed bots (`{bots: [BotCard]}`), of one community or all.
    List {
        /// The community id; absent: every community.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        community: Option<String>,
    },
    /// One bot's card.
    Info {
        /// The community id.
        community: String,
        /// The bot.
        bot: String,
    },
    /// Update one bot (from `source`, else its `update_url`), or every bot when `bot` is
    /// absent.
    Update {
        /// The community id.
        community: String,
        /// The bot; absent: `--all`.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        bot: Option<String>,
        /// A newer package; absent: the bot's `update_url`.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        source: Option<String>,
    },
    /// Replace a bot's grants.
    Grant {
        /// The community id.
        community: String,
        /// The bot.
        bot: String,
        /// Permission bits, decimal; absent: unchanged.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        permissions: Option<String>,
        /// Capabilities by name (`message_content`, `network:<host>`, `storage:<MiB>`, …).
        #[serde(default)]
        capabilities: Vec<String>,
    },
    /// Start a disabled bot.
    Enable {
        /// The community id.
        community: String,
        /// The bot.
        bot: String,
    },
    /// Stop a bot and hide its commands.
    Disable {
        /// The community id.
        community: String,
        /// The bot.
        bot: String,
    },
    /// Remove a bot, its role, commands and data.
    Remove {
        /// The community id.
        community: String,
        /// The bot.
        bot: String,
    },
    /// Set or clear a bot's settings; answers `{values}` (secrets masked).
    Config {
        /// The community id.
        community: String,
        /// The bot.
        bot: String,
        /// `key=value` pairs to set.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        set: Vec<String>,
        /// Keys to clear.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        unset: Vec<String>,
    },
    /// The bot's log lines after `after` (`{lines, next}`).
    Logs {
        /// The community id.
        community: String,
        /// The bot.
        bot: String,
        /// The `next` of an earlier answer.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        after: Option<u64>,
    },
}
