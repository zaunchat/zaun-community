//! Hosted bots in voice channels (ADR-0020): each bot granted `voice` gets a voice thread
//! that joins as the bot (an end-to-end encrypted participant, `zaun-voice`) over the bot's
//! own session, and plays what the bot asks for in real time.
//!
//! A stay that ends without the bot or a moderator asking (the relay went away, the media
//! stranded, the engine saw the connection go) is joined again a few times with backoff,
//! keeping the player and its queue (`recover.rs`); only when that fails does the bot hear
//! `ended`.
//!
//! A host restart is different: the engine opens with nobody in voice, and the bots start
//! again with nothing playing and no queue (tracks, their downloads and pushed streams live
//! in memory only). Putting a bot back in its channel then would leave it there idle, and no
//! `zaun:bot` event could tell it so. Rejoining after a restart is the bot's job: it keeps
//! its channel (and queue) in its own storage and joins again on `ready`.

mod link;
mod queue;
mod recover;
mod source;
mod stream;
mod worker;

use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use crossbeam_channel::{Sender, bounded};
use zaun_bot_runtime::{VoiceOp, VoiceReply};
use zaun_community_protocol::event::Event;

use crate::bots::link::Request;
use worker::{Job, Slot, Worker, refuse};
pub(crate) use worker::{OGG_BUDGET_MAX, VoiceSetup};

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
