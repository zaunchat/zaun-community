//! The `zaun-host` command line: `init`, `run`, `address`, `id`, `status`, `doctor`,
//! `backup`, `restore`, `export`, `import`, `purge`, `compact`, `bot`, `update`, `dev`, `help`.
//!
//! Output never contains keys, passphrases or message content. `address` prints the SimpleX
//! address on purpose (it is how owners and members connect); logs never do.

mod address;
pub mod args;
#[cfg(test)]
mod args_tests;
pub(crate) mod backup;
mod backup_layout;
mod bot;
#[cfg(test)]
mod bot_args_tests;
mod compact;
mod copy;
mod dev;
mod dispatch;
mod doctor;
mod export;
mod id;
mod import;
mod init;
mod purge;
pub(crate) mod restore;
mod run;
pub(crate) mod say;
mod status;
mod store;
mod update;

pub use dispatch::{CONFIG_ENV, config_path, main_with};
