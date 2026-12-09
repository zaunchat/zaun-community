//! `zaun-host doctor`: offline, read-only checks an operator runs before or while hosting.
//!
//! Each check reports `ok`, `warn` or `FAIL` with a one-line reason (`skip` when an earlier
//! failure leaves nothing to check), and any `FAIL` makes the command exit non-zero.
//!
//! Doctor connects to nothing: it opens no socket and contacts no relay, configured or
//! preset. It never holds the store lock, never opens the engine or the SimpleX client, and
//! opens `host.db` and `simplex/chat.db` with SQLite's read-only flag, so it is safe while
//! `run` is serving. It creates no file; reading a database that has a `-wal` file, SQLite
//! may rebuild its `-shm` index (`sqlite::open_read_only`). Its output names paths, modes, counts and server hosts; it never holds
//! keys, passphrases, server fingerprints or the host's address.

mod env;
mod files;
mod keys;
mod memory;
mod report;
mod run;
mod servers;
pub(super) mod sqlite;
mod store;
#[cfg(test)]
mod tests;
mod updates;
mod volume;

pub(super) use files::CHAT_DB;

pub(crate) use env::Env;
pub(crate) use report::{Level, Report};
pub(super) use run::doctor;
#[cfg(test)]
pub(crate) use run::{checks, render};
