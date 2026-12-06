//! [`Msg`]: what the runtime sends a bot's supervisor thread.

use crate::report::BotInput;

/// What the bot thread receives.
#[derive(Debug)]
pub(crate) enum Msg {
    Input(BotInput),
    /// New configuration values.
    Config(Vec<(String, String)>),
}
