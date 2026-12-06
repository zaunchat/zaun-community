//! `bot registry list` and `bot registry reset NAME`.

use super::parse::BotOpts;
use crate::cli::args::command::{ArgError, Command, RegistryOp, err};

impl BotOpts {
    /// `bot registry list` and `bot registry reset NAME`.
    pub(super) fn registry_command(mut self) -> Result<Command, ArgError> {
        let mut pos = std::mem::take(&mut self.positional).into_iter();
        let op = match (pos.next().as_deref(), pos.next(), pos.next()) {
            (Some("list"), None, None) => RegistryOp::List,
            (Some("reset"), Some(name), None) => RegistryOp::Reset(name),
            _ => return err("bot registry takes list, or reset NAME"),
        };
        Ok(Command::Registry {
            source: self.config_source()?,
            op,
            yes: self.yes,
        })
    }
}
