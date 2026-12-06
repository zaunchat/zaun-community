//! The `roles` table. `@everyone` ([`RoleId::EVERYONE`]) is stored, at position 0.

pub(crate) mod admin;
mod table;

pub use table::{RoleRecord, get, insert, list};
