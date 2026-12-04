//! A bot's [`HostLink`]: its calls become [`Request`]s to the bridge thread, which answers
//! once the engine has.

use std::time::Duration;

use crossbeam_channel::{SendTimeoutError, Sender, bounded};
use zaun_bot_runtime::HostLink;
use zaun_community_protocol::ids::BotId;

/// How long a bot waits for the engine's answer.
const ANSWER_WAIT: Duration = Duration::from_secs(15);

/// The engine's answer: the response body JSON, or the error object JSON.
pub type Answer = Result<String, String>;

/// A bot's call, for the bridge thread.
#[derive(Debug)]
pub enum Request {
    /// A protocol command.
    Command {
        /// The bot.
        bot: BotId,
        /// Command name.
        kind: String,
        /// The envelope's channel (base64url).
        channel: Option<String>,
        /// Body JSON.
        body: String,
        /// Where the answer goes.
        reply: Sender<Answer>,
    },
    /// A file for the bot's next message.
    Upload {
        /// The bot.
        bot: BotId,
        /// The channel (base64url).
        channel: String,
        /// File name.
        name: String,
        /// Media type.
        mime: String,
        /// The bytes.
        bytes: Vec<u8>,
        /// Where the attachment id goes.
        reply: Sender<Answer>,
    },
}

/// The link one bot holds.
pub(super) struct Link {
    pub(super) bot: BotId,
    pub(super) tx: Sender<Request>,
    /// The bot's voice thread, when it may join voice (ADR-0020).
    pub(super) voice: Option<std::sync::Arc<super::voice::BotVoice>>,
}

fn error(code: &str, message: &str) -> String {
    serde_json::json!({ "code": code, "message": message }).to_string()
}

impl Link {
    fn ask(&self, make: impl FnOnce(Sender<Answer>) -> Request) -> Answer {
        let (reply, answer) = bounded(1);
        self.tx
            .send_timeout(make(reply), ANSWER_WAIT)
            .map_err(|e| match e {
                SendTimeoutError::Timeout(_) => error("INTERNAL", "the host is busy"),
                SendTimeoutError::Disconnected(_) => error("INTERNAL", "host stopping"),
            })?;
        answer
            .recv_timeout(ANSWER_WAIT)
            .map_err(|_| error("INTERNAL", "no answer from the host"))?
    }
}

impl HostLink for Link {
    fn command(&self, kind: &str, channel_id: Option<&str>, body: String) -> Answer {
        self.ask(|reply| Request::Command {
            bot: self.bot,
            kind: kind.to_owned(),
            channel: channel_id.map(str::to_owned),
            body,
            reply,
        })
    }

    fn upload(&self, channel_id: &str, name: &str, mime: &str, bytes: Vec<u8>) -> Answer {
        self.ask(|reply| Request::Upload {
            bot: self.bot,
            channel: channel_id.to_owned(),
            name: name.to_owned(),
            mime: mime.to_owned(),
            bytes,
            reply,
        })
    }

    fn voice(&self, op: zaun_bot_runtime::VoiceOp) -> Result<zaun_bot_runtime::VoiceReply, String> {
        match &self.voice {
            Some(v) => v.call(op),
            // The runtime checked the grant: the host has no member key to join with (a bot
            // updated by zaun-host 0.3.0 lost it; reinstalling makes a new one).
            None => {
                Err(serde_json::json!({ "code": "CONFLICT", "reason": "no_voice_key" }).to_string())
            }
        }
    }
}
