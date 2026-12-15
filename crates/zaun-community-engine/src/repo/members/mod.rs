//! The `members` table. Rows outlive membership (`left`, `banned`).

pub(crate) mod admin;
pub mod avatar;
pub(crate) mod pages;
pub mod profile;
pub(crate) mod record;
pub mod roles;
pub mod state;
pub mod status;
mod table;

pub use record::{AdmissionOverride, ExitReason, MemberRecord};
pub use table::{get, get_many, insert, key};
