//! Bot management commands (specification §8.13). Install, update, grant, enable, disable,
//! remove, register and logs are the owner's alone; list and get are open to every member.

mod configure;
mod grant;
mod install;
mod list;
mod logs;
mod register;
mod source;
mod state;
mod update;

pub use configure::{Configure, Configured, MASKED};
pub use grant::Grant;
pub use install::{GrantChoice, Install, chosen};
pub use list::{Bots, List};
pub use logs::{LogEntry, LogKind, LogLevel, LogPage, LogSource, Logs};
pub use register::Register;
pub use source::InstallSource;
pub use state::{Disable, Enable, Remove, Target};
pub use update::Update;
