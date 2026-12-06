//! Voice channels (specification §8.12): `voice.join`, `voice.leave`, `voice.update`,
//! `voice.signal`, `voice.keys`, `voice.moderate` (`voice.keys.request` is
//! `voice_keys_request`), and [`reconcile`], which ends the stays of members who lost access
//! or their connection.
//!
//! The host never handles media. It keeps who is in which voice channel, relays signalling
//! and wrapped keys to the one participant they name (live, never stored), and announces
//! joins, leaves and changes to the channel's viewers. Key packages and wrapped keys are
//! opaque bytes here.

pub(crate) mod keys_request;
mod shared;

pub(crate) use shared::peer;
pub use shared::{join, keys, leave, moderate, probe, reconcile, roster, signal, update};
