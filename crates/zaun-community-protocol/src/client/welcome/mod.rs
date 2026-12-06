//! Verification of `session.welcome` (§4.3, §4.5, §6.2).

mod chain;
mod dialled;
mod verify;

pub use dialled::Dialled;
pub use verify::VerifiedWelcome;
pub(super) use verify::{Expectation, verify};
