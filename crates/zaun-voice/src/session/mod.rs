//! One stay in a voice channel over a [`VoiceLink`].

mod handle;
mod join;
mod link;
mod options;

pub use handle::VoiceSession;
pub use link::VoiceLink;
pub use options::{JoinConfig, VoiceOptions};
