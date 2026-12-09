//! Hand-parsed command line (ADR-0008: no CLI framework).

mod bot;
mod command;
mod options;
mod parse;
mod usage;

pub use command::{ArgError, Command, ConfigSource, DEFAULT_CONFIG, RegistryOp, UpdateOp};
pub use options::DATA_DIR_ENV;
pub use parse::parse;
pub use usage::USAGE;
