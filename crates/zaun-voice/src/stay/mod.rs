//! One stay in a voice channel without its transport: the roster and its keys, who offers a
//! connection to whom, a peer's signals that come before it, rekeying and the wait before a
//! new key seals, mute and deafen, and sealing and opening frames.
//!
//! A new epoch seals only once every peer it was made for said it installed the keys
//! ([`Signal::Keyed`](crate::signal::Signal::Keyed)), or after [`ACTIVATE_WITHIN_MS`](machine::ACTIVATE_WITHIN_MS): the host relays keys in a few hundred
//! milliseconds, and a frame sealed before they arrive cannot be opened. Frames go only to the
//! peers the sealing epoch was made for, so a newcomer gets nothing it cannot open.
//!
//! A peer keeps only two of a sender's epochs. A leave while an epoch is pending forces a third
//! at once, and a peer that installs both drops the one still sealing; so the pending epoch
//! seals first when the leaver had what seals and every peer that hears has it, and a forced
//! epoch seals once the peers that hear have it, a newcomer hearing once it says so too.
//!
//! A peer that is deafened (`self_deaf` or `server_deaf`) is wrapped no epoch and sent no
//! frame: one deafened from the start never holds this member's keys (a hosted bot runs inside
//! the host, ADR-0020). Deafening takes it out of the next epoch, and undeafening puts it back
//! into the next one; until that epoch seals for it, it hears nothing. While this stay is
//! deafened itself it installs no peer's keys and says it has none. The audio of a peer that
//! is server-muted or may not speak is dropped before it is opened (specification §8.12).
//!
//! Key changes are coalesced: an epoch is sent at most once per [`COALESCE_MS`](machine::COALESCE_MS); joins, leaves
//! and deafen changes that land within that time after one go into a single next epoch, made
//! when it is over. Two changes rekey at once regardless: a leave while an epoch is pending
//! (that epoch went to the leaver, so it is replaced before it can seal), and a change that
//! leaves nobody to wrap to (it sends nothing).
//!
//! A `voice.keys` lost on the way is recovered (specification §8.12): a peer's frames that do
//! not open for want of a key for [`KEY_MISSING_MS`](machine::KEY_MISSING_MS) make this stay ask that peer for its keys
//! again (`voice.keys.request`), at most once per [`REQUEST_EVERY_MS`](machine::REQUEST_EVERY_MS) per peer. A peer that
//! asks is sent the sealing epoch again, its own entry alone, at most [`ANSWERS_PER_EPOCH`](machine::ANSWERS_PER_EPOCH)
//! times per epoch: every answer spends this member's own `voice.keys` budget.
//!
//! It answers each input with [`Act`]s for the transport to carry out: str0m over UDP in the
//! native build, the browser's WebRTC in WebAssembly. Time is wall milliseconds, given in.

mod machine;

#[cfg(test)]
mod tests;

pub use machine::VoiceEvent;
pub(crate) use machine::{Act, HostInput, Stay};
