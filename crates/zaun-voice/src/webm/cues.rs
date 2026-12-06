//! [`Facts`] about a WebM file and reading its cues.

use std::io;
use std::io::Read;

use super::ebml::{Header, read_body};
use super::elements::{CUES, CUES_MAX, bad};

/// What the demuxer learned of the file.
#[derive(Debug, Clone, Default)]
pub(crate) struct Facts {
    /// The Opus track's number.
    pub(crate) track: Option<u64>,
    /// Nanoseconds per timecode unit.
    pub(crate) scale_ns: u64,
    pub(crate) duration_ms: Option<u64>,
    /// Absolute offset where the Segment's data starts.
    pub(crate) segment: Option<u64>,
    /// Absolute offset of `Cues`, from the SeekHead.
    pub(crate) cues_at: Option<u64>,
    /// (time ms, absolute cluster offset), in order.
    pub(crate) cues: Vec<(u64, u64)>,
}

/// The `Cues` element at the start of `r` (from the SeekHead's position).
///
/// # Errors
/// A read failure, or no `Cues` there.
pub(crate) fn read_cues(r: &mut impl Read, facts: &Facts) -> io::Result<Vec<(u64, u64)>> {
    match Header::read(r)? {
        Some(h) if h.id == CUES => Ok(super::ebml::cues(&read_body(r, h.size, CUES_MAX)?, facts)),
        _ => Err(bad("no WebM cues where the seek head says")),
    }
}
