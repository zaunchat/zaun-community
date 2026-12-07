//! Error bodies (specification §7.2, §11): the `error` object, its enumerated extra fields,
//! and one constructor per error code.

mod body;
mod codes;
mod extras;
mod reason;

pub use body::{ErrorBody, ErrorExtras};
pub use reason::{RateCategory, RateScope, Reason, ReasonField};
