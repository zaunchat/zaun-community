//! `zaun:bot/voice-moderation` (1.1.0) → `voice.moderate` on the bot's connection: the engine
//! checks `MUTE_MEMBERS`, `DEAFEN_MEMBERS`, `MOVE_MEMBERS` and the hierarchy as for any member
//! (specification §8.12).

use crate::prelude::*;

use crate::bindings::zaun::bot::voice_moderation::Host;

impl State {
    fn moderate(&self, body: &Value) -> Result<(), HostError> {
        self.send("voice.moderate", None, body).map(drop)
    }
}

impl Host for State {
    fn mute(&mut self, member_id: String, muted: bool) -> Result<(), HostError> {
        self.moderate(&json!({ "member_id": member_id, "server_mute": muted }))
    }

    fn deafen(&mut self, member_id: String, deafened: bool) -> Result<(), HostError> {
        self.moderate(&json!({ "member_id": member_id, "server_deaf": deafened }))
    }

    fn move_(&mut self, member_id: String, channel_id: String) -> Result<(), HostError> {
        self.moderate(&json!({ "member_id": member_id, "move_to": channel_id }))
    }

    fn disconnect(&mut self, member_id: String) -> Result<(), HostError> {
        self.moderate(&json!({ "member_id": member_id, "disconnect": true }))
    }
}
