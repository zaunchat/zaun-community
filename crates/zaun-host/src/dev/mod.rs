//! `zaun-host dev`: a throwaway local community for bot developers (`zbot dev` drives it).
//!
//! The engine and the bot runtime run as in `run`, but the transport is in-process
//! (`dev::port::DevPort`): no SimpleX client starts, no relay or file server is contacted, and no
//! real data directory is read or written (the state lives in a new temporary folder, or in a
//! `--data` folder that is new, empty or marked by an earlier dev run). The community has
//! `#general`, `#moderation` and a voice channel (signalling only), and two members, "you"
//! (the owner) and "tester". The bot is installed unsigned with everything it asks for
//! granted: **development only**.
//!
//! # Protocol
//! One JSON object per line on standard input; one per line on standard output.
//!
//! In (`as` defaults to "you", `channel` to "general"; an optional `id` comes back in the
//! reply):
//! - `{"say": {"as", "channel", "text", "reply_to"?}}`
//! - `{"command": {"as", "channel", "name", "args": "a b k:v"}}` (or `"options": [...]` as on
//!   the wire)
//! - `{"click": {"as", "message_id", "custom_id", "values"?}}`
//! - `{"submit": {"as", "modal_id", "custom_id", "fields": {"input": "value"}}}`
//! - `{"reload": "<path>"}`: the bot at path, as an update of the running one (its id,
//!   member and storage stay)
//! - `{"config": {"key": "value"}}`, `{"commands": {"as"}}`, `{"quit": null}`
//!
//! Out:
//! - `{"ready": {community, channels, members, bot, data, dev_only}}` once, first
//! - `{"event": {"to": member, "channel"?, "author"?, "event": <the protocol event>}}` for
//!   every event a member receives
//! - `{"log": {bot, level, line, at}}`, `{"crash": {bot, kind, error, at}}`
//! - `{"file": {to, caption, path}}` for a file sent to a member
//! - `{"reply": {"to": request, "ok", "result" | "error", "id"?}}` for every request
//!
//! Standard input closing ends the session.

mod bot;
mod data;
mod events;
mod member;
mod options;
mod package;
mod port;
mod requests;
mod session;
mod setup;

#[cfg(test)]
mod bot_e2e_tests;
#[cfg(test)]
mod tests;

use std::io::Write;
use std::path::PathBuf;

use crossbeam_channel::Receiver;
use serde_json::json;

pub use data::{DataDir, MARKER};
pub use options::{options, words};
pub use package::{DevBot, dev_version, world_of};
pub use session::Session;
pub use setup::MEMBERS;

use crate::prelude::*;

/// `zaun-host dev` options.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DevOptions {
    /// `--bot`: a `.zbot` package or a `.wasm` component.
    pub bot: PathBuf,
    /// `--config KEY=VALUE`: the bot's settings.
    pub config: Vec<(String, String)>,
    /// `--data D`: keep the state in D rather than a temporary folder.
    pub data: Option<PathBuf>,
}

/// Runs a dev session: reads requests from `input` until it closes, writes JSON lines to
/// `out`.
///
/// # Errors
/// [`HostError`] when the session cannot start (the bot file, the folder, the engine).
pub fn run(
    opts: &DevOptions,
    input: &Receiver<String>,
    out: &mut dyn Write,
) -> Result<(), HostError> {
    let bot = DevBot::load(&opts.bot)?;
    let mut s = setup::start(opts, &bot, out)?;
    let result = s.begin(bot, opts).and_then(|()| s.serve(input));
    s.stop();
    result
}

impl Session<'_> {
    /// Installs the bot, sets its settings and writes `ready`.
    fn begin(&mut self, bot: DevBot, opts: &DevOptions) -> Result<(), HostError> {
        let card = self
            .install(bot)
            .map_err(|e| HostError::Dev(format!("installing the bot: {e}")))?;
        if !opts.config.is_empty() {
            let set = opts.config.iter().cloned().collect();
            self.configure(set)
                .map_err(|e| HostError::Dev(format!("--config: {e}")))?;
        }
        let members: serde_json::Map<String, serde_json::Value> = self
            .members
            .iter()
            .map(|m| (m.name.clone(), json!(m.member_id)))
            .collect();
        let ready = json!({"ready": {
            "community": self.community,
            "channels": self.channels,
            "members": members,
            "bot": card,
            "data": self.dir.path(),
            "dev_only": "a throwaway local community: every capability the bot asks for is \
                         granted, nothing reaches a relay, and nothing is kept for a real host",
        }});
        self.emit(&ready);
        Ok(())
    }
}
