//! [`Msg`]: what the runtime sends a bot's supervisor thread.

use crate::report::BotInput;

/// What the bot thread receives.
#[derive(Debug)]
pub(crate) enum Msg {
    Input(BotInput),
    /// New configuration values.
    Config(Vec<(String, String)>),
    /// A held post: its review id, its JSON, and when the host stops waiting.
    Review(u64, String, std::time::Instant),
}
