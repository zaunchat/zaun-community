//! Ogg Opus (RFC 7845) demuxing and Opus packet timing (RFC 6716 §3.1): what an
//! [`AudioResource`](super::AudioResource) reads from a `.opus`/`.ogg` file or from ffmpeg.
//!
//! The input is the bot owner's choice of file, so everything is bounded: a page is at most
//! the 65 307 bytes the format allows, an audio packet at most [`PACKET_MAX`](packet::PACKET_MAX) bytes, and the
//! comment header (which can hold cover art) is skipped without being kept. Pages whose CRC
//! does not match are refused. Chained streams play one after another; pages of other logical
//! streams (a video track) are ignored.

mod opus;
mod packet;
mod seek;

pub(crate) use opus::OggOpus;
#[cfg(test)]
pub(crate) use opus::tests;
pub(crate) use packet::crc32;
pub use packet::packet_samples;
pub(crate) use seek::{last_granule, seek_point};
