//! The WebM element ids and size limits this reader knows.

use std::io;

/// Element ids (with their length markers).
pub(super) const SEGMENT: u32 = 0x1853_8067;

pub(super) const CLUSTER: u32 = 0x1F43_B675;

pub(super) const BLOCK_GROUP: u32 = 0xA0;

pub(super) const BLOCK: u32 = 0xA1;

pub(super) const SIMPLE_BLOCK: u32 = 0xA3;

pub(super) const TIMECODE: u32 = 0xE7;

pub(super) const INFO: u32 = 0x1549_A966;

pub(super) const TRACKS: u32 = 0x1654_AE6B;

pub(super) const SEEK_HEAD: u32 = 0x114D_9B74;

pub(super) const CUES: u32 = 0x1C53_BB6B;

/// The most a header element (Info, Tracks, SeekHead) may hold.
pub(super) const HEAD_MAX: u64 = 1 << 20;

/// The most `Cues` may hold.
pub(super) const CUES_MAX: u64 = 4 << 20;

/// The most one Opus block may hold (a few laced frames).
pub(super) const BLOCK_MAX: u64 = 64 << 10;

pub(super) fn bad(why: &'static str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, why)
}
