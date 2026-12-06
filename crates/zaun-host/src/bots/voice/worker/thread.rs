//! The voice thread's state ([`Worker`]), its setup and its loop.

use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use crossbeam_channel::{Receiver, Sender, never, select};
use zaun_bot_runtime::{Capabilities, HttpConfig, VoiceNotice, VoiceOp, VoiceReply};
use zaun_community_engine::clock::Clock;
use zaun_community_protocol::crypto::SecretKey;
use zaun_community_protocol::ids::{BotId, ChannelId, CommunityId, MemberId};
use zaun_voice::{AudioPlayer, VoiceEvent, VoiceSession};

use crate::bots::voice::link::SessionLink;
use crate::bots::voice::queue::Queue;
use crate::bots::voice::recover::Recovery;
use crate::bots::voice::source::Pushed;
use crate::bots::voice::stream::AudioStream;

/// A voice call and where its answer goes.
pub(in crate::bots::voice) type Job = (VoiceOp, Sender<Result<VoiceReply, String>>);

/// The stay the bridge hands host events to.
pub(in crate::bots::voice) type Slot = Arc<Mutex<Option<VoiceSession>>>;

/// What a bot's voice thread needs.
pub(crate) struct VoiceSetup {
    pub(crate) bot: BotId,
    pub(crate) community: CommunityId,
    pub(crate) me: MemberId,
    pub(crate) key: SecretKey,
    pub(crate) http: Arc<HttpConfig>,
    pub(crate) caps: Capabilities,
    pub(crate) clock: Arc<dyn Clock>,
    /// Media may go directly to listeners when the host has no relay.
    pub(crate) direct: bool,
    pub(crate) notices: Sender<(BotId, VoiceNotice)>,
    /// Most bytes of Ogg tracks the bot may have handed over at once (queued and playing):
    /// its memory grant, at most [`OGG_BUDGET_MAX`]. They live in the host, outside the
    /// bot's own memory limit.
    pub(crate) ogg_budget: usize,
}

/// The largest [`VoiceSetup::ogg_budget`].
pub(crate) const OGG_BUDGET_MAX: usize = 64 << 20;

pub(in crate::bots::voice) struct Worker {
    pub(super) setup: VoiceSetup,
    pub(super) link: Arc<SessionLink>,
    pub(super) slot: Slot,
    pub(super) player: AudioPlayer,
    pub(super) channel: Option<ChannelId>,
    /// The queue, the playing entry and the loop mode.
    pub(super) queue: Queue,
    pub(super) pushed: Option<Pushed>,
    /// The bot's own audio stream, with its title, while open.
    pub(super) stream: Option<(AudioStream, Option<String>)>,
    /// The last stream's resource id: its late player events are ignored.
    pub(super) last_stream: Option<u64>,
    /// Who else is in the bot's voice channel, oldest first.
    pub(super) participants: Vec<MemberId>,
    /// The rejoin pending after a stay ended that nobody asked to end.
    pub(super) recovery: Recovery,
    /// The resource handed to the player and not started yet: its position is 0 and its
    /// length unknown until the player's `TrackStart`, whatever the player still reports.
    pub(super) starting: Option<u64>,
    /// A track `skip` ended ahead of the player, with the queue left empty: its `TrackEnd`
    /// (the bot hears `track-end` then) also owes `queue-ended`.
    pub(super) skipped_last: Option<u64>,
}

/// An error object, as the runtime reads it.
pub(in crate::bots::voice) fn refuse(code: &str, reason: Option<&str>) -> String {
    serde_json::json!({ "code": code, "reason": reason }).to_string()
}

impl Worker {
    pub(in crate::bots::voice) fn new(
        setup: VoiceSetup,
        link: Arc<SessionLink>,
        slot: Slot,
    ) -> Result<Self, String> {
        let player = AudioPlayer::new().map_err(|e| e.to_string())?;
        Ok(Self {
            setup,
            link,
            slot,
            player,
            channel: None,
            queue: Queue::default(),
            pushed: None,
            stream: None,
            last_stream: None,
            participants: Vec::new(),
            recovery: Recovery::default(),
            starting: None,
            skipped_last: None,
        })
    }

    pub(super) fn notify(&self, n: VoiceNotice) {
        let _ = self.setup.notices.try_send((self.setup.bot, n));
    }

    pub(super) fn session_events(&self) -> Receiver<VoiceEvent> {
        let slot = self.slot.lock().unwrap_or_else(PoisonError::into_inner);
        slot.as_ref()
            .map_or_else(never, VoiceSession::event_receiver)
    }

    /// Runs until the bot's voice handle is dropped.
    pub(in crate::bots::voice) fn run(mut self, jobs: &Receiver<Job>) {
        let player_events = self.player.event_receiver();
        loop {
            let stay = self.session_events();
            select! {
                recv(jobs) -> job => match job {
                    Ok((op, reply)) => {
                        let answer = self.op(op);
                        let _ = reply.send(answer);
                    }
                    Err(_) => break,
                },
                recv(stay) -> e => match e {
                    Ok(e) => self.stay_event(e),
                    // The stay's threads are gone and its `Ended` was lost.
                    Err(_) => self.stay_ended(None, None),
                },
                recv(player_events) -> e => if let Ok(e) = e { self.player_event(e) },
                default(Duration::from_millis(500)) => {}
            }
            self.rejoin_due();
        }
        self.end_stay();
    }
}
