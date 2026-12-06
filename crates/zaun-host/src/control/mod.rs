//! The local control socket (`hosting.md`, "`zaun-host bot`"; ADR-0019).
//!
//! `zaun-host run` listens on `<data_dir>/control.sock` (mode 0600, inside the 0700 data
//! directory, so only the operator's user can connect). `zaun-host bot …` sends one request
//! per connection: one JSON line in, one JSON line out. The running host answers through a
//! [`BotControl`], which the bot runtime implements; until it is wired, [`NotWired`] answers.

mod client;
mod find;
pub mod grants;
mod handler;
mod request;
mod server;
#[cfg(test)]
mod tests;

pub use client::request;
pub use find::{Find, PackageArg};
pub use handler::{BotControl, NotWired, refusal};
pub use request::{BotRequest, MAX_LINE};
pub use server::ControlServer;
