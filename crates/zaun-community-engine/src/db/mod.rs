//! The host database, `host.db` (`schema.md`, ADR-0008).
//!
//! [`Writer::open`] creates the file with mode 0600 (Unix), applies the connection settings
//! of `schema.md`, refuses a schema newer than this binary and applies pending
//! [`MIGRATIONS`] in one transaction. The [`Writer`] is the single owner of the write
//! connection (ADR-0002).

mod backfill;
mod error;
mod file;
pub mod incarnation;
mod migrate;
pub mod secrets;
mod writer;

pub use error::DbError;
pub use migrate::{MIGRATIONS, Migration, SCHEMA_VERSION};
pub use writer::Writer;

/// `busy_timeout` in milliseconds (`schema.md`, "Connection settings").
pub const BUSY_TIMEOUT_MS: u64 = 5_000;
