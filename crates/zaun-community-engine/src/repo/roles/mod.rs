//! The `roles` table. `@everyone` ([`RoleId::EVERYONE`](zaun_community_protocol::ids::RoleId::EVERYONE)) is stored, at position 0.

pub(crate) mod admin;
mod table;

pub use table::{RoleRecord, get, insert, list};
