//! The `audit_log` table (specification §8.8) and the active lockdown read
//! (specification §8.10), both small per-community records.

pub(crate) mod read;
mod table;

pub use table::{AuditRecord, active_lockdown, insert};
