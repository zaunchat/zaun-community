//! The local control socket (`hosting.md`, "`zaun-host bot`"; ADR-0019).
//!
//! `zaun-host run` listens on `<data_dir>/control.sock` (mode 0600, inside the 0700 data
//! directory, so only the operator's user can connect). `zaun-host bot …` sends one request
//! per connection: one JSON line in, one JSON line out. The running host answers through a
//! [`BotControl`], which the bot runtime implements; until it is wired, [`NotWired`] answers.

mod client;
pub mod grants;
mod server;
#[cfg(test)]
mod tests;

pub use client::request;
pub use server::ControlServer;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

/// Longest request or response line, bytes.
pub const MAX_LINE: u64 = 1 << 20;

/// One operator request about bots. Communities and bots are named by their base64url ids
/// (a bot also by its `app_id`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum BotRequest {
    /// Read and verify a package and answer `{manifest, publisher, signed, sha3}` (and for a
    /// registry release `{registry, version, mark, advisories, yanked}`) without installing it.
    Inspect {
        /// The package: a file path on the host, an `https://` URL the host downloads, or
        /// `APP_ID[@VERSION]` resolved through a registry ([`PackageArg`]).
        source: String,
        /// How to find it.
        #[serde(default, flatten)]
        find: Find,
    },
    /// Install a package into a community.
    Install {
        /// The community id.
        community: String,
        /// The package, as in `inspect`.
        source: String,
        /// Grants to give, by name (`--grant`); `None`: everything the manifest asks for,
        /// within the operator's ceiling.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        grant: Option<Vec<String>>,
        /// How to find it.
        #[serde(default, flatten)]
        find: Find,
    },
    /// Bots in the configured registries' verified catalogs.
    Search {
        /// Only this registry.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        registry: Option<String>,
        /// Matched against app id, name and summary; empty lists every bot.
        #[serde(default)]
        query: String,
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
    /// Update one bot (from `source`, else through the registry it came from or its
    /// `update_url`), or every bot when `bot` is absent; with `check`, only report.
    Update {
        /// The community id.
        community: String,
        /// The bot; absent: `--all`.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        bot: Option<String>,
        /// A newer package (a file or an `https://` URL); absent: through a registry.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        source: Option<String>,
        /// Report available updates, advisories, yanks and revoked keys; apply nothing.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        check: bool,
        /// The `SHA3-256` (hex) `source` must have.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        sha3: Option<String>,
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

/// How `inspect` and `install` find a package.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Find {
    /// The registry to resolve an app id through (`--registry`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub registry: Option<String>,
    /// Take the newest pre-release (`--prerelease`).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub prerelease: bool,
    /// The `SHA3-256` (hex) a file or URL must have (`--sha3`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sha3: Option<String>,
    /// The operator confirmed installing a yanked version they named.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub yank_confirmed: bool,
}

/// What a package argument names (`integration.md` section 3): `https://…` is a URL, an
/// argument with a `/` or ending in `.zbot` is a file, anything else is `APP_ID[@VERSION]`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PackageArg {
    /// Downloaded by the host.
    Url(String),
    /// Read by the host.
    File(String),
    /// Resolved through a registry.
    App {
        /// The app id.
        app_id: String,
        /// The version after `@`.
        version: Option<String>,
    },
}

impl PackageArg {
    /// Classifies `arg`.
    #[must_use]
    pub fn parse(arg: &str) -> Self {
        if arg.contains("://") {
            Self::Url(arg.to_owned())
        } else if arg.contains('/') || arg.ends_with(".zbot") {
            Self::File(arg.to_owned())
        } else {
            let (app_id, version) = match arg.split_once('@') {
                Some((a, v)) => (a.to_owned(), Some(v.to_owned())),
                None => (arg.to_owned(), None),
            };
            Self::App { app_id, version }
        }
    }
}

/// What the running host does with operator requests. Answers are JSON objects; an object
/// with an `error` string is a refusal.
pub trait BotControl: Send + Sync + 'static {
    /// Handles one request.
    fn handle(&self, request: BotRequest) -> Value;
}

/// The answer before the bot runtime is wired in.
#[derive(Debug, Clone, Copy, Default)]
pub struct NotWired;

impl BotControl for NotWired {
    fn handle(&self, _request: BotRequest) -> Value {
        json!({ "error": "bots not wired yet" })
    }
}

/// The refusal in an answer, if it is one.
#[must_use]
pub fn refusal(answer: &Value) -> Option<&str> {
    answer.get("error").and_then(Value::as_str)
}
