//! WebM (Matroska) Opus demuxing, as YouTube serves itag 251 and `yt-dlp -f 251` saves it:
//! the `A_OPUS` track's frames are sent unchanged (no decode, no re-encode).
//!
//! The reader walks elements in order and treats `Segment`, `Cluster` and `BlockGroup` as
//! transparent, so files of unknown size (live WebM) stream like any other. The bytes are
//! untrusted: nothing is allocated from a declared size beyond a small per-element cap, other
//! tracks' blocks (video) are skipped without being kept, and every parse is bounds-checked.

mod cues;
mod ebml;
mod elements;
mod reader;

pub(crate) use cues::{Facts, read_cues};
pub(crate) use reader::Webm;
