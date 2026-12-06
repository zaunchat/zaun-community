//! [`VoiceLink`]: the transport a voice session talks to the host over.

use zaun_community_protocol::command::voice::{Join, Joined, Keys, KeysRequest, Signal, Update};

/// How a stay talks to its host: the member's (or bot's) connection. Calls may block until
/// the host answers; they are made from the stay's own threads, never the media thread.
pub trait VoiceLink: Send + Sync + 'static {
    /// `voice.join` in the join's channel.
    ///
    /// # Errors
    /// The host's refusal, as text.
    fn join(&self, body: Join) -> Result<Joined, String>;
    /// `voice.signal`.
    ///
    /// # Errors
    /// The host's refusal.
    fn signal(&self, body: Signal) -> Result<(), String>;
    /// `voice.keys`.
    ///
    /// # Errors
    /// The host's refusal.
    fn keys(&self, body: Keys) -> Result<(), String>;
    /// `voice.keys.request`: ask a participant to send its keys again.
    ///
    /// # Errors
    /// The host's refusal.
    fn keys_request(&self, body: KeysRequest) -> Result<(), String>;
    /// `voice.update`.
    ///
    /// # Errors
    /// The host's refusal.
    fn update(&self, body: Update) -> Result<(), String>;
    /// `voice.leave` (best effort).
    fn leave(&self);
}
