//! Canonical binary encoding of signed objects (specification §3.1, ADR-0006).
//!
//! | Type | Encoding |
//! |---|---|
//! | `u8`…`u64` | fixed width, big-endian |
//! | `bool` | `0x00` / `0x01`; anything else is an error |
//! | `bytes[N]` | exactly N bytes |
//! | `bytes`, `string` | `u32` length, then the bytes (strings: valid UTF-8, not normalised) |
//! | `option<T>` | `0x00`, or `0x01` then `T` |
//! | `list<T>` | `u32` count, then each element |
//!
//! Every variable field has a limit, enforced by both the [`Writer`] and the [`Reader`], so a
//! value that encodes also decodes. A length or count is checked against the limit and the
//! remaining input before anything is allocated. There is exactly one encoding per value.

mod codec;
mod error;
mod impls;
mod reader;
mod writer;

pub use codec::{Decode, Encode, from_bytes, to_bytes};
pub use error::{DecodeError, EncodeError};
pub use reader::Reader;
pub use writer::Writer;

#[cfg(test)]
mod tests;
