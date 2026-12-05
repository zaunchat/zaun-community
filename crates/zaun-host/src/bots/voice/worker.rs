//! One hosted bot's voice thread: it runs the bot's voice calls in order, and turns the stay's
//! and the player's events into notices for the bot. Joining blocks this thread only.

mod audio;
mod ops;
mod rejoin;
#[cfg(test)]
mod tests;

use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use crossbeam_channel::{Receiver, Sender, never, select};
use zaun_bot_runtime::{Capabilities, HttpConfig, VoiceNotice, VoiceOp, VoiceReply};
use zaun_community_engine::clock::Clock;
use zaun_community_protocol::crypto::SecretKey;
use zaun_community_protocol::ids::{BotId, ChannelId, CommunityId, MemberId};
use zaun_voice::{AudioPlayer, AudioPlayerEvent, VoiceEvent, VoiceSession};

use super::link::SessionLink;
use super::queue::{Next, Queue};
use super::recover::Recovery;
use super::source::Pushed;
use super::stream::AudioStream;

/// A voice call and where its answer goes.
pub(super) type Job = (VoiceOp, Sender<Result<VoiceReply, String>>);

/// The stay the bridge hands host events to.
pub(super) type Slot = Arc<Mutex<Option<VoiceSession>>>;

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

pub(super) struct Worker {
    setup: VoiceSetup,
    link: Arc<SessionLink>,
    slot: Slot,
    player: AudioPlayer,
    channel: Option<ChannelId>,
    /// The queue, the playing entry and the loop mode.
    queue: Queue,
    pushed: Option<Pushed>,
    /// The bot's own audio stream, with its title, while open.
    stream: Option<(AudioStream, Option<String>)>,
    /// The last stream's resource id: its late player events are ignored.
    last_stream: Option<u64>,
    /// Who else is in the bot's voice channel, oldest first.
    participants: Vec<MemberId>,
    /// The rejoin pending after a stay ended that nobody asked to end.
    recovery: Recovery,
    /// The resource handed to the player and not started yet: its position is 0 and its
    /// length unknown until the player's `TrackStart`, whatever the player still reports.
    starting: Option<u64>,
    /// A track `skip` ended ahead of the player, with the queue left empty: its `TrackEnd`
    /// (the bot hears `track-end` then) also owes `queue-ended`.
    skipped_last: Option<u64>,
}

/// An error object, as the runtime reads it.
pub(super) fn refuse(code: &str, reason: Option<&str>) -> String {
    serde_json::json!({ "code": code, "reason": reason }).to_string()
}

impl Worker {
    pub(super) fn new(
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

    fn notify(&self, n: VoiceNotice) {
        let _ = self.setup.notices.try_send((self.setup.bot, n));
    }

    fn session_events(&self) -> Receiver<VoiceEvent> {
        let slot = self.slot.lock().unwrap_or_else(PoisonError::into_inner);
        slot.as_ref()
            .map_or_else(never, VoiceSession::event_receiver)
    }

    /// Runs until the bot's voice handle is dropped.
    pub(super) fn run(mut self, jobs: &Receiver<Job>) {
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

    fn stay_event(&mut self, e: VoiceEvent) {
        match e {
            VoiceEvent::Joined(p) if p.member_id != self.setup.me => {
                if !self.participants.contains(&p.member_id) {
                    self.participants.push(p.member_id);
                }
                self.notify(VoiceNotice::MemberJoined(p.member_id.to_b64()));
            }
            // The list no longer holds the member when the bot hears it left.
            VoiceEvent::Left { member, .. } if member != self.setup.me => {
                self.participants.retain(|m| *m != member);
                self.notify(VoiceNotice::MemberLeft(member.to_b64()));
            }
            VoiceEvent::Ended { reason, moved_to } => self.stay_ended(reason, moved_to),
            _ => {}
        }
    }

    fn player_event(&mut self, e: AudioPlayerEvent) {
        match e {
            // The bot's stream is not a track: it hears audio-closed instead.
            AudioPlayerEvent::TrackStart { id, .. } | AudioPlayerEvent::TrackEnd { id, .. }
                if self.stream_id() == Some(id) || self.last_stream == Some(id) =>
            {
                if matches!(e, AudioPlayerEvent::TrackEnd { .. }) {
                    self.stream_closed(true);
                }
            }
            AudioPlayerEvent::TrackStart { title, id } => {
                if self.starting == Some(id) {
                    self.starting = None;
                }
                self.notify(VoiceNotice::TrackStart(title));
            }
            AudioPlayerEvent::TrackEnd { title, id, reason } => {
                self.notify(VoiceNotice::TrackEnd(title));
                if self.skipped_last == Some(id) {
                    self.skipped_last = None;
                    self.notify(VoiceNotice::QueueEnded);
                }
                match self.queue.ended(id, reason) {
                    Some(Next::Play(entry)) => {
                        if let Err(e) = self.start(entry) {
                            self.notify(VoiceNotice::TrackError(e));
                        }
                    }
                    Some(Next::Idle { queue_ended }) => {
                        self.pushed = None;
                        if queue_ended {
                            self.notify(VoiceNotice::QueueEnded);
                        }
                    }
                    None => {}
                }
            }
            AudioPlayerEvent::Error { error, .. } => self.notify(VoiceNotice::TrackError(error)),
            AudioPlayerEvent::StateChange { .. } => {}
        }
    }

    pub(super) fn stream_id(&self) -> Option<u64> {
        self.stream.as_ref().map(|(s, _)| s.id)
    }

    /// The stream ended: `audio-closed`, once. With `go_on`, the queue plays again if the
    /// stream had nothing parked under it.
    pub(super) fn stream_closed(&mut self, go_on: bool) {
        let Some((s, _)) = self.stream.take() else {
            return;
        };
        self.last_stream = Some(s.id);
        self.notify(VoiceNotice::AudioClosed);
        if go_on
            && self.queue.current.is_none()
            && let Some(next) = self.queue.next()
            && let Err(e) = self.start(next)
        {
            self.notify(VoiceNotice::TrackError(e));
        }
    }

    /// Leaves the channel (if in one) and stops playing.
    fn end_stay(&mut self) {
        let session = self
            .slot
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take();
        if let Some(s) = session {
            s.unsubscribe(&self.player);
            s.leave();
        }
        self.player.stop();
        self.stream_closed(false);
        self.queue = Queue::default();
        self.pushed = None;
        self.starting = None;
        self.skipped_last = None;
        self.channel = None;
        self.participants.clear();
        self.recovery.cancel();
    }
}
