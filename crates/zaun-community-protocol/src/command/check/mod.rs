//! Body decoding and the state-free checks shared by every command group.

mod codec;
mod fields;

pub(crate) use codec::{decode, nullable, opt_bytes};
pub use fields::JSON_SAFE_MAX;
pub(crate) use fields::{
    count, emoji, json_safe, known_bits, not_everyone, not_null, opt_text, page, range, set, text,
    unique,
};
