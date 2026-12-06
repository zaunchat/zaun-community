//! The `invites` and `invite_roles` tables (specification §8.6). Only the secret's hash is
//! stored; lookups by hash are the one unscoped query (`schema.md`, tenant isolation).

pub(crate) mod admitted;
pub(crate) mod manage;
mod table;

pub use manage::{add_use, list, revoke, roles};
pub(crate) use table::{COLUMNS, decode};
pub use table::{InviteRecord, by_secret, get, insert};
