//! Playing audio into voice sessions, in the shape of discord.js's `@discordjs/voice`: an
//! [`AudioPlayer`] plays [`AudioResource`]s, and every [`VoiceSession`] subscribed to it sends
//! what it plays. One player can feed sessions in several communities at once.
//!
//! ```no_run
//! # use zaun_voice::{AudioPlayer, AudioPlayerEvent, AudioResource, VoiceSession};
//! # fn demo(voice: &VoiceSession) -> zaun_voice::Result<()> {
//! let player = AudioPlayer::new()?;
//! voice.subscribe(&player);
//! player.play(AudioResource::ogg_file("intro.opus")?);           // Ogg Opus: no transcoding
//! for event in player.events() {
//!     if let AudioPlayerEvent::TrackEnd { .. } = event {
//!         // pick the next song
//!     }
//! }
//! # Ok(()) }
//! ```
//!
//! Packets are sent on absolute 20 ms (or whatever each packet holds) deadlines, so the
//! stream keeps real time; after a stall of more than [`LATE`] the schedule restarts instead
//! of bursting. A player with nobody able to send (no subscriber, or every one muted) pauses
//! itself instead of playing into nothing, and resumes when someone can hear it again.
//!
//! [`VoiceSession`]: super::VoiceSession

use std::collections::VecDeque;
use std::fmt;
use std::io::{self, Read};
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use crossbeam_channel::{Receiver, Sender, unbounded};
use zaun_community_protocol::ids::VoiceSessionId;

use super::media::Input;
use super::ogg::{OggOpus, packet_samples};
use super::track::{FileTrack, RangeSource, SeekError};
use crate::error::{Error, Result};

/// The largest Opus packet sent: str0m would split a larger one over several RTP packets,
/// which no receiver can decode. 1000 bytes is 400 kbit/s at 20 ms, far above any usual
/// music bitrate.
pub const OPUS_PACKET_MAX: usize = 1_000;
/// How far behind schedule the player may fall before it restarts the schedule.
pub const LATE: Duration = Duration::from_millis(100);
/// Opus silence (RFC 6716 §3.1 TOC `0xf8`, 20 ms): sent a few times when playback stops, so
/// receivers' decoders do not interpolate the last sound.
const SILENCE: [u8; 3] = [0xf8, 0xff, 0xfe];
const SILENCE_FRAMES: u8 = 5;
/// Samples per second (Opus in WebRTC is always 48 kHz).
const RATE: u64 = 48_000;
/// How long [`AudioPlayer::seek`] waits for the player thread (a seek may fetch twice).
const SEEK_WAIT: Duration = Duration::from_secs(25);

#[allow(
    clippy::disallowed_methods,
    reason = "playback keeps real time; the player thread owns its schedule"
)]
fn now() -> Instant {
    Instant::now()
}

/// A voice session's way in, held by a player. It does not keep the session alive: once the
/// session ends, sending fails and the player drops it.
#[derive(Clone)]
pub(crate) struct Sink {
    pub(crate) session: VoiceSessionId,
    pub(crate) input: Sender<Input>,
    pub(crate) can_send: Arc<AtomicBool>,
}

/// What a player is doing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AudioPlayerStatus {
    /// Nothing to play.
    Idle,
    /// Sending a resource.
    Playing,
    /// Paused with [`AudioPlayer::pause`].
    Paused,
    /// Paused because no subscribed session can send (none subscribed, or all muted or
    /// without `SPEAK`); resumes by itself.
    AutoPaused,
}

/// Why a resource stopped playing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrackEndReason {
    /// It played to its end.
    Finished,
    /// [`AudioPlayer::skip`].
    Skipped,
    /// [`AudioPlayer::play`] started another one.
    Replaced,
    /// [`AudioPlayer::stop`].
    Stopped,
    /// It could not be read (an [`AudioPlayerEvent::Error`] came first).
    Failed,
}

/// What a player tells the application.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AudioPlayerEvent {
    /// The status changed.
    StateChange {
        /// Before.
        from: AudioPlayerStatus,
        /// Now.
        to: AudioPlayerStatus,
    },
    /// A resource started playing.
    TrackStart {
        /// Its title, if it was given one.
        title: Option<String>,
        /// Its [`AudioResource::id`].
        id: u64,
    },
    /// A resource ended: played out, skipped, replaced, stopped or failed.
    TrackEnd {
        /// Its title, if it was given one.
        title: Option<String>,
        /// Its [`AudioResource::id`].
        id: u64,
        /// Why.
        reason: TrackEndReason,
    },
    /// A resource could not be read (the track ends), or a packet was skipped.
    Error {
        /// Its title, if it was given one.
        title: Option<String>,
        /// What happened; names no path or URL.
        error: String,
    },
}

enum Source {
    Ogg(OggOpus<Box<dyn Read + Send>>),
    Packets(Box<dyn Iterator<Item = Vec<u8>> + Send>),
    File(Box<FileTrack>),
}

/// Something to play: Opus packets, from an Ogg Opus file or stream, or from the application.
/// Nothing here transcodes: a host never starts another program for a bot.
pub struct AudioResource {
    id: u64,
    title: Option<String>,
    source: Source,
}

/// A new resource id: unique in this process.
fn next_id() -> u64 {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    NEXT.fetch_add(1, Ordering::Relaxed)
}

impl fmt::Debug for AudioResource {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let kind = match self.source {
            Source::Ogg(_) => "ogg",
            Source::Packets(_) => "packets",
            Source::File(_) => "file",
        };
        f.debug_struct("AudioResource")
            .field("title", &self.title)
            .field("source", &kind)
            .finish()
    }
}

impl AudioResource {
    /// An Ogg Opus stream (`.opus`, or `.ogg` holding Opus), sent as it is.
    pub fn ogg(reader: impl Read + Send + 'static) -> Self {
        Self {
            id: next_id(),
            title: None,
            source: Source::Ogg(OggOpus::new(Box::new(reader))),
        }
    }

    /// An Ogg Opus file, sent as it is; titled with its file name.
    ///
    /// # Errors
    /// [`Error::Audio`] when the file cannot be opened.
    pub fn ogg_file(path: impl AsRef<Path>) -> Result<Self> {
        let path = path.as_ref();
        let file = std::fs::File::open(path)
            .map_err(|e| Error::Audio(format!("cannot open the file: {}", e.kind())))?;
        Ok(Self::ogg(io::BufReader::new(file)).titled_from(path))
    }

    /// An Ogg Opus file read through `src`, which can open it at any offset: its length is
    /// known when the file says, and it can [`seek`](AudioPlayer::seek) when `src` takes
    /// ranges. Ogg or WebM is told from the first bytes; a format it cannot read fails the
    /// track with "unsupported audio format".
    pub fn file(src: Box<dyn RangeSource>) -> Self {
        Self {
            id: next_id(),
            title: None,
            source: Source::File(Box::new(FileTrack::new(src))),
        }
    }

    /// Opus packets the application made (each one 2.5 to 120 ms, as its TOC byte says).
    pub fn opus_packets(
        packets: impl IntoIterator<Item = Vec<u8>, IntoIter: Send + 'static>,
    ) -> Self {
        Self {
            id: next_id(),
            title: None,
            source: Source::Packets(Box::new(packets.into_iter())),
        }
    }

    /// Names the resource (the events carry it).
    #[must_use]
    pub fn with_title(mut self, title: impl Into<String>) -> Self {
        self.title = Some(title.into());
        self
    }

    fn titled_from(mut self, path: &Path) -> Self {
        self.title = path.file_name().map(|n| n.to_string_lossy().into_owned());
        self
    }

    /// The title, if any.
    #[must_use]
    pub fn title(&self) -> Option<&str> {
        self.title.as_deref()
    }

    /// This resource's id, unique in the process: the player's events carry it.
    #[must_use]
    pub const fn id(&self) -> u64 {
        self.id
    }

    /// The next packet, `None` at the end.
    fn next_packet(&mut self) -> io::Result<Option<Vec<u8>>> {
        match &mut self.source {
            Source::Ogg(o) => o.next_packet(),
            Source::Packets(p) => Ok(p.next()),
            Source::File(f) => f.next_packet(),
        }
    }

    /// Its length, when known.
    fn duration_ms(&self) -> Option<u64> {
        match &self.source {
            Source::File(f) => f.duration_ms(),
            _ => None,
        }
    }

    /// Moves to `ms`; where playback now is.
    fn seek(&mut self, ms: u64) -> std::result::Result<u64, SeekError> {
        match &mut self.source {
            Source::File(f) => f.seek(ms),
            _ => Err(SeekError::Unsupported),
        }
    }
}

/// What the application asked for, picked up by the player thread.
struct State {
    status: AudioPlayerStatus,
    paused: bool,
    /// Replaces the current resource.
    play: Option<AudioResource>,
    queue: VecDeque<AudioResource>,
    /// Ends the current resource, for this reason.
    end_current: Option<TrackEndReason>,
    subs: Vec<Sink>,
    quit: bool,
    /// Plays over the current resource, which waits (parked) at its position until this one
    /// ends.
    interject: Option<AudioResource>,
    /// A seek the player thread carries out, and where its answer goes.
    seek: Option<(u64, Sender<std::result::Result<(), SeekError>>)>,
}

/// "Not known" in [`Shared::duration_ms`].
const UNKNOWN: u64 = u64::MAX;

struct Shared {
    state: Mutex<State>,
    wake: Condvar,
    events: Sender<AudioPlayerEvent>,
    /// Media time of the current resource sent so far, ms (0 when idle).
    position_ms: AtomicU64,
    /// The current resource's length, ms, or [`UNKNOWN`].
    duration_ms: AtomicU64,
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// Plays [`AudioResource`]s, one at a time, into every subscribed voice session.
pub struct AudioPlayer {
    shared: Arc<Shared>,
    events: Receiver<AudioPlayerEvent>,
    thread: Option<JoinHandle<()>>,
}

impl fmt::Debug for AudioPlayer {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AudioPlayer")
            .field("status", &self.status())
            .finish_non_exhaustive()
    }
}

impl AudioPlayer {
    /// A player, idle, with its own thread.
    ///
    /// # Errors
    /// [`Error::Audio`] when the thread cannot start.
    pub fn new() -> Result<Self> {
        let (tx, events) = unbounded();
        let shared = Arc::new(Shared {
            state: Mutex::new(State {
                status: AudioPlayerStatus::Idle,
                paused: false,
                play: None,
                queue: VecDeque::new(),
                end_current: None,
                subs: Vec::new(),
                quit: false,
                interject: None,
                seek: None,
            }),
            wake: Condvar::new(),
            position_ms: AtomicU64::new(0),
            duration_ms: AtomicU64::new(UNKNOWN),
            events: tx,
        });
        let run = Arc::clone(&shared);
        let thread = std::thread::Builder::new()
            .name("zaun-audio-player".into())
            .spawn(move || Playback::new(run).run())
            .map_err(|e| Error::Audio(format!("thread: {e}")))?;
        Ok(Self {
            shared,
            events,
            thread: Some(thread),
        })
    }

    fn with(&self, f: impl FnOnce(&mut State)) {
        f(&mut self.shared.lock());
        self.shared.wake.notify_all();
    }

    /// Plays `resource` now, ending the current one; the queue stays.
    pub fn play(&self, resource: AudioResource) {
        self.with(|s| {
            s.play = Some(resource);
            s.paused = false;
        });
    }

    /// Plays `resource` now over the current one, which waits at its position and goes on
    /// when `resource` ends (a bot's own audio stream over its music). Stopping drops both.
    pub fn interject(&self, resource: AudioResource) {
        self.with(|s| {
            s.interject = Some(resource);
            s.paused = false;
        });
    }

    /// Plays `resource` after the current one and those queued before it.
    pub fn enqueue(&self, resource: AudioResource) {
        self.with(|s| s.queue.push_back(resource));
    }

    /// Ends the current resource; the next queued one plays.
    pub fn skip(&self) {
        self.with(|s| s.end_current = Some(TrackEndReason::Skipped));
    }

    /// Ends the current resource and empties the queue: the player goes idle.
    pub fn stop(&self) {
        self.with(|s| {
            s.end_current = Some(TrackEndReason::Stopped);
            s.play = None;
            s.queue.clear();
            s.paused = false;
        });
    }

    /// Pauses; `false` when there was nothing playing.
    pub fn pause(&self) -> bool {
        let mut was = false;
        self.with(|s| {
            was = matches!(
                s.status,
                AudioPlayerStatus::Playing | AudioPlayerStatus::AutoPaused
            );
            s.paused = was || s.paused;
        });
        was
    }

    /// Resumes after [`pause`](Self::pause); `false` when it was not paused.
    pub fn unpause(&self) -> bool {
        let mut was = false;
        self.with(|s| {
            was = s.paused;
            s.paused = false;
        });
        was
    }

    /// How far into the current resource playback is: the media time sent to listeners, ms.
    /// Pauses do not advance it; 0 when idle.
    #[must_use]
    pub fn position_ms(&self) -> u64 {
        self.shared.position_ms.load(Ordering::Relaxed)
    }

    /// The current resource's length, ms, when known (a file that says it).
    #[must_use]
    pub fn duration_ms(&self) -> Option<u64> {
        let d = self.shared.duration_ms.load(Ordering::Relaxed);
        (d != UNKNOWN).then_some(d)
    }

    /// Moves the current resource to `ms` (past its end, it ends as if played out).
    ///
    /// # Errors
    /// [`SeekError::NothingPlays`]; [`SeekError::Unsupported`] for a resource that cannot
    /// seek; [`SeekError::Failed`] when reading failed.
    pub fn seek(&self, ms: u64) -> std::result::Result<(), SeekError> {
        let (tx, rx) = crossbeam_channel::bounded(1);
        self.with(|s| s.seek = Some((ms, tx)));
        rx.recv_timeout(SEEK_WAIT)
            .unwrap_or_else(|_| Err(SeekError::Failed("the seek took too long".into())))
    }

    /// What the player is doing.
    #[must_use]
    pub fn status(&self) -> AudioPlayerStatus {
        self.shared.lock().status
    }

    /// Resources waiting after the current one.
    #[must_use]
    pub fn queue_len(&self) -> usize {
        self.shared.lock().queue.len()
    }

    /// The next event, or `None` when none arrives within `timeout`.
    #[must_use]
    pub fn next_event(&self, timeout: Duration) -> Option<AudioPlayerEvent> {
        self.events.recv_timeout(timeout).ok()
    }

    /// The events, blocking; ends when the player is dropped.
    pub fn events(&self) -> impl Iterator<Item = AudioPlayerEvent> + Send + 'static {
        self.events.clone().into_iter()
    }

    /// The event queue itself, to `select!` on with other channels.
    #[must_use]
    pub fn event_receiver(&self) -> Receiver<AudioPlayerEvent> {
        self.events.clone()
    }

    pub(crate) fn subscribe(&self, sink: Sink) {
        self.with(|s| {
            s.subs.retain(|x| x.session != sink.session);
            s.subs.push(sink);
        });
    }

    pub(crate) fn unsubscribe(&self, session: VoiceSessionId) {
        self.with(|s| s.subs.retain(|x| x.session != session));
    }
}

impl Drop for AudioPlayer {
    fn drop(&mut self) {
        self.with(|s| s.quit = true);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

/// The player thread's own state.
struct Playback {
    shared: Arc<Shared>,
    current: Option<AudioResource>,
    next_at: Instant,
    silence: u8,
    warned_large: bool,
    /// Where the current resource started (0, or a seek's point), ms.
    base_ms: u64,
    /// Samples of it sent since.
    played: u64,
    /// The resource an interjection paused, with its `base_ms` and `played`.
    parked: Option<(AudioResource, u64, u64)>,
}

impl Playback {
    fn new(shared: Arc<Shared>) -> Self {
        Self {
            shared,
            current: None,
            next_at: now(),
            silence: 0,
            warned_large: false,
            base_ms: 0,
            played: 0,
            parked: None,
        }
    }

    /// Parks the current resource and plays `r` over it.
    fn interject(&mut self, r: AudioResource) {
        if let Some(cur) = self.current.take() {
            // An interjection over an interjection replaces it; the first parked one waits.
            if self.parked.is_none() {
                self.parked = Some((cur, self.base_ms, self.played));
            } else {
                self.current = Some(cur);
                self.end_track(TrackEndReason::Replaced);
            }
        }
        self.start_track(r);
    }

    /// Publishes the position and length.
    fn publish(&self) {
        let (pos, dur) = match &self.current {
            Some(r) => (
                self.base_ms + self.played / (RATE / 1_000),
                r.duration_ms().unwrap_or(UNKNOWN),
            ),
            None => (0, UNKNOWN),
        };
        self.shared.position_ms.store(pos, Ordering::Relaxed);
        self.shared.duration_ms.store(dur, Ordering::Relaxed);
    }

    /// Carries out a seek on the current resource.
    fn seek(&mut self, ms: u64) -> std::result::Result<(), SeekError> {
        let r = self.current.as_mut().ok_or(SeekError::NothingPlays)?;
        let at = r.seek(ms)?;
        self.base_ms = at;
        self.played = 0;
        self.next_at = now();
        self.publish();
        Ok(())
    }

    fn emit(&self, e: AudioPlayerEvent) {
        let _ = self.shared.events.send(e);
    }

    fn set_status(&self, s: &mut State, to: AudioPlayerStatus) {
        if s.status != to {
            let from = std::mem::replace(&mut s.status, to);
            self.emit(AudioPlayerEvent::StateChange { from, to });
        }
    }

    fn end_track(&mut self, reason: TrackEndReason) {
        if let Some(r) = self.current.take() {
            self.silence = SILENCE_FRAMES;
            let (title, id) = (r.title.clone(), r.id);
            drop(r);
            if reason == TrackEndReason::Stopped {
                self.parked = None;
            } else if reason != TrackEndReason::Replaced
                && let Some((p, base, played)) = self.parked.take()
            {
                // The parked resource goes on where it was.
                self.current = Some(p);
                self.base_ms = base;
                self.played = played;
                self.silence = 0;
                self.next_at = now();
            }
            self.publish();
            self.emit(AudioPlayerEvent::TrackEnd { title, id, reason });
        }
    }

    fn start_track(&mut self, r: AudioResource) {
        self.end_track(TrackEndReason::Replaced);
        self.warned_large = false;
        self.emit(AudioPlayerEvent::TrackStart {
            title: r.title.clone(),
            id: r.id,
        });
        self.current = Some(r);
        self.base_ms = 0;
        self.played = 0;
        self.publish();
        self.next_at = now();
    }

    fn run(mut self) {
        loop {
            // A seek is done here, outside the state lock: it may read from the network.
            let seek = self.shared.lock().seek.take();
            if let Some((ms, reply)) = seek {
                let _ = reply.send(self.seek(ms));
                continue;
            }
            let subs = {
                let shared = Arc::clone(&self.shared);
                let mut s = shared.lock();
                if s.quit {
                    break;
                }
                if let Some(reason) = s.end_current.take() {
                    self.end_track(reason);
                }
                if let Some(r) = s.play.take() {
                    self.start_track(r);
                }
                if let Some(r) = s.interject.take() {
                    self.interject(r);
                }
                if self.current.is_none()
                    && self.silence == 0
                    && let Some(r) = s.queue.pop_front()
                {
                    self.start_track(r);
                }
                let audible = s.subs.iter().any(|x| x.can_send.load(Ordering::Relaxed));
                let status = match (&self.current, s.paused, audible) {
                    (None, ..) => AudioPlayerStatus::Idle,
                    (Some(_), true, _) => AudioPlayerStatus::Paused,
                    (Some(_), false, false) => AudioPlayerStatus::AutoPaused,
                    (Some(_), false, true) => AudioPlayerStatus::Playing,
                };
                if s.status == AudioPlayerStatus::Playing && status != AudioPlayerStatus::Playing {
                    self.silence = self.silence.max(SILENCE_FRAMES);
                }
                self.set_status(&mut s, status);
                // Wait for the next deadline, or for something to do.
                let t = now();
                let busy = status == AudioPlayerStatus::Playing || self.silence > 0;
                if !busy || t < self.next_at {
                    let wait = if busy {
                        self.next_at - t
                    } else {
                        Duration::from_millis(250)
                    };
                    drop(shared.wake.wait_timeout(s, wait));
                    continue;
                }
                if t > self.next_at + LATE {
                    self.next_at = t;
                }
                s.subs.clone()
            };
            let (packet, media) = if self.silence > 0 {
                self.silence -= 1;
                (Some(SILENCE.to_vec()), false)
            } else {
                (self.read(), true)
            };
            let Some(packet) = packet else {
                continue;
            };
            let samples = packet_samples(&packet).unwrap_or(960);
            if media {
                self.played += u64::from(samples);
                self.publish();
            }
            let mut gone = Vec::new();
            for sub in &subs {
                if sub.can_send.load(Ordering::Relaxed)
                    && sub
                        .input
                        .send(Input::Audio {
                            frame: packet.clone(),
                            samples,
                        })
                        .is_err()
                {
                    gone.push(sub.session);
                }
            }
            if !gone.is_empty() {
                self.shared
                    .lock()
                    .subs
                    .retain(|x| !gone.contains(&x.session));
            }
            self.next_at += Duration::from_micros(u64::from(samples) * 1_000_000 / RATE);
        }
        self.current = None;
    }

    /// The current resource's next packet to send, or `None` (ended, failed, or skipped).
    fn read(&mut self) -> Option<Vec<u8>> {
        let r = self.current.as_mut()?;
        match r.next_packet() {
            Ok(Some(p)) if packet_samples(&p).is_none() => {
                let title = r.title.clone();
                self.skipped(title, "a packet that is not Opus was skipped");
                None
            }
            Ok(Some(p)) if p.len() > OPUS_PACKET_MAX => {
                let title = r.title.clone();
                self.skipped(title, "an Opus packet too large to send was skipped");
                None
            }
            Ok(Some(p)) => Some(p),
            Ok(None) => {
                self.end_track(TrackEndReason::Finished);
                None
            }
            Err(e) => {
                let title = r.title.clone();
                self.emit(AudioPlayerEvent::Error {
                    title,
                    error: e.to_string(),
                });
                self.end_track(TrackEndReason::Failed);
                None
            }
        }
    }

    fn skipped(&mut self, title: Option<String>, why: &str) {
        if !std::mem::replace(&mut self.warned_large, true) {
            self.emit(AudioPlayerEvent::Error {
                title,
                error: why.into(),
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sink(n: u8) -> (Sink, Receiver<Input>, Arc<AtomicBool>) {
        let (tx, rx) = unbounded();
        let can = Arc::new(AtomicBool::new(true));
        let s = Sink {
            session: VoiceSessionId::from_bytes([n; 16]),
            input: tx,
            can_send: Arc::clone(&can),
        };
        (s, rx, can)
    }

    fn frames(rx: &Receiver<Input>, within: Duration) -> Vec<(Vec<u8>, Instant)> {
        let end = now() + within;
        let mut out = Vec::new();
        while let Ok(i) = rx.recv_timeout(end.saturating_duration_since(now())) {
            if let Input::Audio { frame, .. } = i {
                out.push((frame, now()));
            }
        }
        out
    }

    fn numbered(n: u16) -> AudioResource {
        AudioResource::opus_packets((0..n).map(|i| {
            let [a, b] = i.to_be_bytes();
            vec![0xfc, a, b]
        }))
    }

    fn until(p: &AudioPlayer, want: impl Fn(&AudioPlayerEvent) -> bool) -> bool {
        while let Some(e) = p.next_event(Duration::from_secs(3)) {
            if want(&e) {
                return true;
            }
        }
        false
    }

    #[test]
    fn packets_go_out_in_order_in_real_time_then_silence_and_idle() {
        let player = AudioPlayer::new().unwrap();
        let (s, rx, _) = sink(1);
        player.subscribe(s);
        player.play(numbered(25).with_title("tone"));
        let got = frames(&rx, Duration::from_millis(900));
        let sound: Vec<_> = got.iter().filter(|(f, _)| f[0] == 0xfc).collect();
        assert_eq!(sound.len(), 25);
        for (i, (f, _)) in sound.iter().enumerate() {
            assert_eq!(u16::from_be_bytes([f[1], f[2]]), u16::try_from(i).unwrap());
        }
        // 24 intervals of 20 ms: about 480 ms, not a burst.
        let span = sound[24].1 - sound[0].1;
        assert!(
            span >= Duration::from_millis(440) && span <= Duration::from_millis(700),
            "{span:?}"
        );
        assert_eq!(got.iter().filter(|(f, _)| f[..] == SILENCE).count(), 5);
        assert!(until(
            &player,
            |e| matches!(e, AudioPlayerEvent::TrackEnd { title, reason: TrackEndReason::Finished, .. } if title.as_deref() == Some("tone"))
        ));
        assert!(until(&player, |e| *e
            == AudioPlayerEvent::StateChange {
                from: AudioPlayerStatus::Playing,
                to: AudioPlayerStatus::Idle
            }));
    }

    #[test]
    fn pause_and_muted_subscribers_hold_the_track_and_the_queue_plays_in_order() {
        let player = AudioPlayer::new().unwrap();
        let (s, rx, can) = sink(1);
        // Nobody can hear: auto-paused, nothing consumed.
        can.store(false, Ordering::Relaxed);
        player.subscribe(s);
        player.play(numbered(10).with_title("one"));
        player.enqueue(numbered(3).with_title("two"));
        assert!(until(&player, |e| matches!(
            e,
            AudioPlayerEvent::StateChange {
                to: AudioPlayerStatus::AutoPaused,
                ..
            }
        )));
        assert!(frames(&rx, Duration::from_millis(150)).is_empty());
        can.store(true, Ordering::Relaxed);
        assert!(player.pause());
        assert!(until(&player, |e| matches!(
            e,
            AudioPlayerEvent::StateChange {
                to: AudioPlayerStatus::Paused,
                ..
            }
        )));
        assert!(frames(&rx, Duration::from_millis(150)).is_empty());
        assert!(player.unpause());
        let got = frames(&rx, Duration::from_millis(800));
        let sound: Vec<u16> = got
            .iter()
            .filter(|(f, _)| f[0] == 0xfc)
            .map(|(f, _)| u16::from_be_bytes([f[1], f[2]]))
            .collect();
        assert_eq!(sound, [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 0, 1, 2]);
        assert_eq!(player.queue_len(), 0);
    }

    #[test]
    fn stop_skip_and_a_gone_session_are_handled() {
        let player = AudioPlayer::new().unwrap();
        let (s, rx, _) = sink(1);
        player.subscribe(s);
        player.play(numbered(1_000));
        player.enqueue(numbered(1_000));
        assert!(!frames(&rx, Duration::from_millis(100)).is_empty());
        player.skip();
        assert!(until(&player, |e| matches!(
            e,
            AudioPlayerEvent::TrackStart { .. }
        )));
        player.stop();
        assert!(until(&player, |e| matches!(
            e,
            AudioPlayerEvent::StateChange {
                to: AudioPlayerStatus::Idle,
                ..
            }
        )));
        assert_eq!(player.queue_len(), 0);
        // The session ended: the player forgets it.
        drop(rx);
        player.play(numbered(5));
        std::thread::sleep(Duration::from_millis(200));
        assert!(player.shared.lock().subs.is_empty());
        // Oversized and non-Opus packets are skipped, with one error.
        let (s, rx, _) = sink(2);
        player.subscribe(s);
        player.play(AudioResource::opus_packets(vec![
            vec![0xfc; OPUS_PACKET_MAX + 1],
            vec![],
            vec![0xfc, 0, 7],
        ]));
        assert!(until(&player, |e| matches!(
            e,
            AudioPlayerEvent::Error { .. }
        )));
        let got = frames(&rx, Duration::from_millis(300));
        assert!(got.iter().any(|(f, _)| f[..] == [0xfc, 0, 7]));
        assert!(got.iter().all(|(f, _)| f.len() <= OPUS_PACKET_MAX));
    }

    #[test]
    fn an_ogg_resource_plays_its_packets() {
        let player = AudioPlayer::new().unwrap();
        let (s, rx, _) = sink(1);
        player.subscribe(s);
        player.play(AudioResource::ogg(io::Cursor::new(
            super::super::ogg::tests::stream(3, 4),
        )));
        let got = frames(&rx, Duration::from_millis(400));
        let sound: Vec<_> = got
            .iter()
            .filter(|(f, _)| f[0] == 0xfc)
            .map(|(f, _)| f[1])
            .collect();
        assert_eq!(sound, [0, 1, 2, 3]);
    }

    #[test]
    fn track_ends_say_which_track_and_why() {
        let player = AudioPlayer::new().unwrap();
        let (s, _rx, _) = sink(1);
        player.subscribe(s);
        let ends = |p: &AudioPlayer, n: usize| {
            let mut out = Vec::new();
            while out.len() < n {
                match p.next_event(Duration::from_secs(3)) {
                    Some(AudioPlayerEvent::TrackEnd { id, reason, .. }) => out.push((id, reason)),
                    Some(_) => {}
                    None => break,
                }
            }
            out
        };
        let (a, b, c, d) = (numbered(500), numbered(500), numbered(500), numbered(3));
        let ids = (a.id(), b.id(), c.id(), d.id());
        assert!(ids.0 != ids.1 && ids.1 != ids.2);
        player.play(a);
        std::thread::sleep(Duration::from_millis(50));
        player.play(b);
        assert_eq!(ends(&player, 1), [(ids.0, TrackEndReason::Replaced)]);
        player.skip();
        assert_eq!(ends(&player, 1), [(ids.1, TrackEndReason::Skipped)]);
        player.play(c);
        std::thread::sleep(Duration::from_millis(50));
        player.stop();
        assert_eq!(ends(&player, 1), [(ids.2, TrackEndReason::Stopped)]);
        player.play(d);
        assert_eq!(ends(&player, 1), [(ids.3, TrackEndReason::Finished)]);
    }

    #[test]
    fn a_file_reports_position_and_length_and_seeks() {
        use crate::track::tests::{Mem, file};
        let player = AudioPlayer::new().unwrap();
        let (s, rx, _) = sink(1);
        player.subscribe(s);
        assert_eq!(player.seek(10), Err(SeekError::NothingPlays));
        // 50 pages of 100 ms: 5 s.
        player.play(AudioResource::file(Box::new(Mem(file(50), true))));
        let _ = frames(&rx, Duration::from_millis(300));
        let at = player.position_ms();
        assert!((100..=600).contains(&at), "{at}");
        assert_eq!(player.duration_ms(), Some(5_000));
        player.seek(3_000).unwrap();
        let after = player.position_ms();
        assert!((3_000..3_200).contains(&after), "{after}");
        // Pushed packets cannot seek.
        player.play(numbered(100));
        std::thread::sleep(Duration::from_millis(50));
        assert_eq!(player.seek(10), Err(SeekError::Unsupported));
        assert_eq!(player.duration_ms(), None);
    }

    #[test]
    fn an_interjection_plays_over_the_track_which_then_goes_on() {
        let player = AudioPlayer::new().unwrap();
        let (s, rx, _) = sink(1);
        player.subscribe(s);
        player.play(numbered(20).with_title("song"));
        std::thread::sleep(Duration::from_millis(110));
        let voice = AudioResource::opus_packets((0..3).map(|i| vec![0xfc, 0xee, i]));
        player.interject(voice);
        let got = frames(&rx, Duration::from_millis(900));
        let sound: Vec<(u8, u8)> = got
            .iter()
            .filter(|(f, _)| f[0] == 0xfc)
            .map(|(f, _)| (f[1], f[2]))
            .collect();
        let at = sound.iter().position(|(a, _)| *a == 0xee).unwrap();
        // The song stops, the voice plays, and the song goes on without losing a packet.
        assert_eq!(&sound[at..at + 3], [(0xee, 0), (0xee, 1), (0xee, 2)]);
        let song: Vec<u8> = sound
            .iter()
            .filter(|(a, _)| *a == 0)
            .map(|(_, b)| *b)
            .collect();
        assert_eq!(song, (0..20).collect::<Vec<u8>>());
        assert_eq!(sound.len(), 23);
    }
}
