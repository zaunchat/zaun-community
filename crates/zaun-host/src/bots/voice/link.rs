//! A hosted bot's voice stay talks to the engine over the bot's own session: each call is a
//! [`Request::Command`] to the bridge, answered once the engine has. The stay answers members'
//! `voice.keys.request`s itself (`zaun_voice`): the bot's sealing epoch goes out again as
//! `voice.keys` through [`VoiceLink::keys`]. A hosted bot never listens, so it never asks.

use std::time::Duration;

use crossbeam_channel::{Sender, bounded};
use zaun_community_protocol::command::voice::{
    Join, Joined, Keys, KeysRequest, Leave, Signal, Update,
};
use zaun_community_protocol::ids::BotId;
use zaun_voice::VoiceLink;

use crate::bots::link::Request;

/// How long a voice command waits for the engine.
const WAIT: Duration = Duration::from_secs(15);

/// The bot's session, as its voice stay sees it.
pub(super) struct SessionLink {
    pub(super) bot: BotId,
    pub(super) tx: Sender<Request>,
}

impl SessionLink {
    fn send(&self, kind: &str, channel: Option<String>, body: String) -> Result<String, String> {
        let (reply, answer) = bounded(1);
        self.tx
            .send(Request::Command {
                bot: self.bot,
                kind: kind.to_owned(),
                channel,
                body,
                reply,
            })
            .map_err(|_| "host stopping".to_owned())?;
        answer
            .recv_timeout(WAIT)
            .map_err(|_| "no answer from the host".to_owned())?
    }

    fn command<B: serde::Serialize>(
        &self,
        kind: &str,
        channel: Option<String>,
        body: &B,
    ) -> Result<String, String> {
        let body = serde_json::to_string(body).map_err(|e| e.to_string())?;
        self.send(kind, channel, body)
    }
}

impl VoiceLink for SessionLink {
    fn join(&self, body: Join) -> Result<Joined, String> {
        let channel = body.channel_id.map(|c| c.to_b64());
        let answer = self.command("voice.join", channel, &body)?;
        serde_json::from_str(&answer).map_err(|e| format!("voice.join answer: {e}"))
    }

    fn signal(&self, body: Signal) -> Result<(), String> {
        self.command("voice.signal", None, &body).map(|_| ())
    }

    fn keys(&self, body: Keys) -> Result<(), String> {
        self.command("voice.keys", None, &body).map(|_| ())
    }

    fn keys_request(&self, body: KeysRequest) -> Result<(), String> {
        self.command("voice.keys.request", None, &body).map(|_| ())
    }

    fn update(&self, body: Update) -> Result<(), String> {
        self.command("voice.update", None, &body).map(|_| ())
    }

    fn leave(&self) {
        let _ = self.command("voice.leave", None, &Leave {});
    }
}
