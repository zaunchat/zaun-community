//! [`BotVoice`]: a bot's voice calls handed to its voice thread.

use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use crossbeam_channel::{Sender, bounded};
use zaun_bot_runtime::{VoiceOp, VoiceReply};
use zaun_community_protocol::event::Event;

use super::link;
use super::worker::{Job, Slot, VoiceSetup, Worker, refuse};
use crate::bots::link::Request;

/// How long a bot waits for a voice call (a join takes up to about 10 s).
const ANSWER_WAIT: Duration = Duration::from_secs(20);

/// A bot's voice: its calls go to the voice thread; the bridge hands it host events.
pub(crate) struct BotVoice {
    jobs: Sender<Job>,
    slot: Slot,
}

impl std::fmt::Debug for BotVoice {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("BotVoice").finish_non_exhaustive()
    }
}

impl BotVoice {
    /// Starts the bot's voice thread; its stay talks to the engine through `requests`.
    pub(crate) fn start(setup: VoiceSetup, requests: Sender<Request>) -> Result<Arc<Self>, String> {
        let link = Arc::new(link::SessionLink {
            bot: setup.bot,
            tx: requests,
        });
        let slot: Slot = Arc::new(Mutex::new(None));
        let worker = Worker::new(setup, link, Arc::clone(&slot))?;
        let (jobs, rx) = bounded(16);
        std::thread::Builder::new()
            .name("zaun-bot-voice".into())
            .spawn(move || worker.run(&rx))
            .map_err(|e| e.to_string())?;
        Ok(Arc::new(Self { jobs, slot }))
    }

    /// Runs a voice call on the voice thread and waits for its answer.
    pub(crate) fn call(&self, op: VoiceOp) -> Result<VoiceReply, String> {
        let (reply, answer) = bounded(1);
        self.jobs
            .send((op, reply))
            .map_err(|_| refuse("INTERNAL", Some("voice stopped")))?;
        answer
            .recv_timeout(ANSWER_WAIT)
            .map_err(|_| refuse("INTERNAL", Some("voice did not answer")))?
    }

    /// Hands a host event to the bot's stay. Returns whether it was the stay's alone.
    pub(crate) fn host_event(&self, event: &Event) -> bool {
        let slot = self.slot.lock().unwrap_or_else(PoisonError::into_inner);
        slot.as_ref().is_some_and(|s| s.host_event(event))
    }
}
