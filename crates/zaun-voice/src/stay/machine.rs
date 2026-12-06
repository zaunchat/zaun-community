//! The stay state machine: the roster, keys and signals of one stay in a voice channel.

use crate::prelude::*;

use std::collections::{BTreeMap, BTreeSet};

use zaun_community_protocol::command::voice::{Joined, Keys as KeysBody};
use zaun_community_protocol::crypto::voice::VoiceError;
use zaun_community_protocol::event::{
    VoiceKeys, VoiceKeysRequest, VoiceLeft, VoiceLeftReason, VoiceSignal,
};

use crate::keys::AddError;

/// The longest a new epoch waits for its peers to say they installed it (RFC 9605 §4.4.1)
/// before it seals anyway: a peer that never says so (an older client) still has the keys.
pub(crate) const ACTIVATE_WITHIN_MS: u64 = 3_000;
/// Sealed signals kept for a voice session not yet known (it joins in the same breath): they
/// open once its key package is verified.
pub(super) const EARLY_SIGNALS: usize = 8;
/// Voice sessions whose early signals are kept.
pub(super) const EARLY_SESSIONS: usize = 16;
/// The shortest time between two epochs sent (`voice.keys`): changes within it are coalesced.
pub(crate) const COALESCE_MS: u64 = 1_000;
/// How long a peer's frames go without a key before its keys are asked for again.
pub(crate) const KEY_MISSING_MS: u64 = 2_000;
/// The shortest time between two `voice.keys.request`s to the same peer.
pub(crate) const REQUEST_EVERY_MS: u64 = 5_000;
/// Answers to one peer's requests per epoch: the original lost and one answer lost too.
pub(crate) const ANSWERS_PER_EPOCH: u8 = 2;

/// What happens in a voice session.
#[cfg_attr(
    target_arch = "wasm32",
    allow(
        dead_code,
        reason = "the browser decodes frames itself and says when it connects"
    )
)]
#[derive(Debug, Clone)]
pub enum VoiceEvent {
    /// Someone joined the channel (no key package: that stays inside the session).
    Joined(VoiceParticipant),
    /// Someone changed mute or deafen, or a moderator did.
    Updated(VoiceParticipant),
    /// Someone left the channel.
    Left {
        /// The member.
        member: MemberId,
        /// Why.
        reason: VoiceLeftReason,
    },
    /// The media connection to a participant is up.
    Connected(MemberId),
    /// An Opus frame from a participant, decrypted.
    Audio {
        /// Who spoke.
        member: MemberId,
        /// The Opus frame.
        frame: Vec<u8>,
    },
    /// This member's keys moved to a new epoch (someone joined or left).
    Rekeyed(u32),
    /// The host listed another key for `member` than the one this client saw first, so the
    /// participant was skipped: no media and no keys go to it. Either the member replaced its
    /// key, or the host is putting itself in the member's place; compare
    /// the member's key fingerprint with the member out of band.
    KeyChanged {
        /// The member whose key changed.
        member: MemberId,
    },
    /// The session ended: left, moved or disconnected by a moderator, the host went away, or
    /// the media relay ended the allocation (never replaced by a direct path).
    /// When moved, rejoin in `moved_to`.
    Ended {
        /// Why, when the host said.
        reason: Option<VoiceLeftReason>,
        /// The channel a moderator moved this member to.
        moved_to: Option<ChannelId>,
    },
    /// Something was skipped safely (a peer whose key package did not verify, a refused
    /// signal); the text names no key or address.
    Warning(String),
}

/// What the host says about the channel, for the stay.
#[derive(Debug, Clone)]
pub(crate) enum HostInput {
    Joined(VoiceParticipant),
    Updated(VoiceParticipant),
    Left(VoiceLeft),
    Signal(VoiceSignal),
    Keys(VoiceKeys),
    /// A peer has no key for this member's sealing epoch.
    KeysRequest(VoiceKeysRequest),
    /// The host connection closed, or this member was removed.
    Gone,
}

/// What the transport does next.
#[cfg_attr(
    target_arch = "wasm32",
    allow(dead_code, reason = "the browser transport looks the member up itself")
)]
#[derive(Debug)]
pub(crate) enum Act {
    /// Make a connection for `session`; `offer` when this side makes the offer.
    Open {
        session: VoiceSessionId,
        member: MemberId,
        offer: bool,
    },
    /// Drop the connection for `session`.
    Close(VoiceSessionId),
    /// A peer's signal, opened, for the connection that `Open` made.
    Signal(VoiceSessionId, Signal),
    /// Send `signal` to a peer through the host (`voice.signal`), sealed with
    /// [`Stay::seal_signal`].
    Tell {
        session: VoiceSessionId,
        member: MemberId,
        signal: Signal,
    },
    /// Publish this member's new keys (`voice.keys`), or one peer's entry again.
    Keys(KeysBody),
    /// Ask a peer to send its keys again (`voice.keys.request`).
    RequestKeys(MemberId),
    /// Tell the application.
    Event(VoiceEvent),
    /// The stay is over; tell the application and stop.
    End(VoiceEvent),
}

/// What the stay knows of another participant.
pub(super) struct Peer {
    pub(super) member: MemberId,
    /// Not deafened: this member's epochs are wrapped to it.
    pub(super) listens: bool,
    /// Neither server-muted nor without `SPEAK`: its audio is played.
    pub(super) audible: bool,
}

impl Peer {
    pub(super) const fn of(p: &VoiceParticipant) -> Self {
        Self {
            member: p.member_id,
            listens: listens(p),
            audible: audible(p),
        }
    }
}

/// Whether `p` hears: neither it nor a moderator deafened it.
pub(super) const fn listens(p: &VoiceParticipant) -> bool {
    !p.self_deaf && !p.server_deaf
}

/// Whether `p`'s audio may be played (specification §8.12: a client MUST NOT play a
/// participant that is server-muted or has `can_speak: false`).
pub(super) const fn audible(p: &VoiceParticipant) -> bool {
    !p.server_mute && p.can_speak
}

pub(crate) struct Stay {
    pub(super) me: MemberId,
    pub(super) my_session: VoiceSessionId,
    pub(super) keys: StayKeys,
    pub(super) peers: BTreeMap<VoiceSessionId, Peer>,
    /// Sealed signals of voice sessions not yet known.
    pub(super) early: BTreeMap<VoiceSessionId, Vec<Vec<u8>>>,
    pub(super) self_mute: bool,
    pub(super) self_deaf: bool,
    pub(super) server_mute: bool,
    pub(super) server_deaf: bool,
    pub(super) can_speak: bool,
    /// Never undeafened, whatever it is told: a hosted bot's stay (ADR-0020).
    pub(super) never_listen: bool,
    /// The newest epoch, waiting for its peers before it seals.
    pub(super) pending: Option<Pending>,
    /// Another rekey is due once the pending epoch seals (someone joined meanwhile).
    pub(super) deferred: bool,
    /// The peers the sealing epoch was made for that have it (or whose wait is over): the only
    /// ones frames go to.
    pub(super) hears: BTreeSet<VoiceSessionId>,
    /// The sealing epoch's peers that have not said they installed it (newcomers when a forced
    /// epoch sealed early): each hears once it says so, all of them at its deadline.
    pub(super) late: Option<Pending>,
    /// When the last epoch was sent: the next one waits until [`COALESCE_MS`] after it.
    pub(super) last_sent: Option<u64>,
    /// A coalesced rekey: when it is made, and whether it is forced (a leave).
    pub(super) due: Option<(u64, bool)>,
    /// Peers whose frames did not open for want of a key, since when. Kept per peer stay;
    /// a peer's entry goes when its frames open or it leaves.
    pub(super) missing: BTreeMap<VoiceSessionId, u64>,
    /// When each peer was last asked for its keys; goes when the peer leaves.
    pub(super) asked: BTreeMap<VoiceSessionId, u64>,
    /// Answers sent to each peer's requests: the epoch and how many; goes when it leaves.
    pub(super) answered: BTreeMap<VoiceSessionId, (u32, u8)>,
}

/// An epoch made and sent, not yet sealing.
pub(super) struct Pending {
    pub(super) epoch: u32,
    /// The peers it was made for.
    pub(super) recipients: BTreeSet<VoiceSessionId>,
    /// Those that have not said they installed it.
    pub(super) waiting: BTreeSet<VoiceSessionId>,
    /// Wall ms at which it seals anyway.
    pub(super) deadline: u64,
    /// Made for a leave: it seals once the peers that hear have it.
    pub(super) forced: bool,
}

impl Pending {
    /// Whether every peer in `hears` said it installed it.
    pub(super) fn heard_by(&self, hears: &BTreeSet<VoiceSessionId>) -> bool {
        self.waiting.is_disjoint(hears)
    }
}

impl Stay {
    pub(crate) fn new(
        me: MemberId,
        joined: &Joined,
        keys: StayKeys,
        self_mute: bool,
        self_deaf: bool,
        never_listen: bool,
    ) -> Self {
        let mine = joined.participants.iter().find(|p| p.member_id == me);
        Self {
            me,
            my_session: joined.voice_session,
            keys,
            peers: BTreeMap::new(),
            early: BTreeMap::new(),
            self_mute,
            self_deaf: self_deaf || never_listen,
            server_mute: mine.is_some_and(|p| p.server_mute),
            server_deaf: mine.is_some_and(|p| p.server_deaf),
            can_speak: mine.is_none_or(|p| p.can_speak),
            never_listen,
            pending: None,
            deferred: false,
            hears: BTreeSet::new(),
            late: None,
            last_sent: None,
            due: None,
            missing: BTreeMap::new(),
            asked: BTreeMap::new(),
            answered: BTreeMap::new(),
        }
    }

    /// Whether frames go out: not muted by this member or a moderator, and allowed to speak.
    pub(crate) const fn can_send(&self) -> bool {
        !self.self_mute && !self.server_mute && self.can_speak
    }

    pub(crate) const fn deafened(&self) -> bool {
        self.self_deaf || self.server_deaf
    }

    /// The participants already in the channel: verify each and offer it a connection.
    pub(crate) fn begin(&mut self, joined: &Joined, wall: u64) -> Vec<Act> {
        let mut acts = Vec::new();
        for p in &joined.participants {
            if p.voice_session == self.my_session || p.member_id == self.me {
                continue;
            }
            if self.add_peer(p, &mut acts) {
                acts.push(Act::Open {
                    session: p.voice_session,
                    member: p.member_id,
                    offer: true,
                });
            }
        }
        self.rekey(wall, false, &mut acts);
        acts
    }

    pub(crate) fn on_host(&mut self, input: HostInput, wall: u64) -> Vec<Act> {
        let mut acts = Vec::new();
        match input {
            HostInput::Gone => acts.push(Act::End(VoiceEvent::Ended {
                reason: None,
                moved_to: None,
            })),
            // Only this stay's own end: leaving another channel to join this one names the old one.
            HostInput::Left(l) if l.voice_session == self.my_session => {
                acts.push(Act::End(VoiceEvent::Ended {
                    reason: Some(l.reason),
                    moved_to: l.moved_to,
                }));
            }
            HostInput::Joined(p) => {
                if p.member_id != self.me && self.add_peer(&p, &mut acts) {
                    acts.push(Act::Open {
                        session: p.voice_session,
                        member: p.member_id,
                        offer: false,
                    });
                    for data in self.early.remove(&p.voice_session).unwrap_or_default() {
                        self.on_signal(p.voice_session, &data, wall, &mut acts);
                    }
                    self.rekey(wall, false, &mut acts);
                }
                acts.push(Act::Event(VoiceEvent::Joined(public(p))));
            }
            HostInput::Updated(p) => {
                if p.member_id == self.me {
                    self.server_mute = p.server_mute;
                    self.server_deaf = p.server_deaf;
                    self.can_speak = p.can_speak;
                } else {
                    self.peer_updated(&p, wall, &mut acts);
                }
                acts.push(Act::Event(VoiceEvent::Updated(public(p))));
            }
            HostInput::Left(l) => {
                if self.peers.remove(&l.voice_session).is_some() {
                    acts.push(Act::Close(l.voice_session));
                }
                self.early.remove(&l.voice_session);
                self.forget(&l.voice_session);
                let had = self.stop_hearing(&l.voice_session);
                if self.keys.remove(&l.voice_session).is_some() {
                    // The leaver must not open what comes next: rekey now, even over a
                    // pending epoch (which it had). The peers that hear would then drop the
                    // sealing epoch for the two newer ones, so the pending one seals first
                    // when they all have it and the leaver had nothing less.
                    if had
                        && self
                            .pending
                            .as_ref()
                            .is_some_and(|p| p.heard_by(&self.hears))
                    {
                        self.deferred = false;
                        self.activate(wall, &mut acts);
                    }
                    self.rekey(wall, true, &mut acts);
                }
                self.activate_if_ready(wall, &mut acts);
                acts.push(Act::Event(VoiceEvent::Left {
                    member: l.member_id,
                    reason: l.reason,
                }));
            }
            HostInput::Signal(s) if self.peers.contains_key(&s.voice_session) => {
                self.on_signal(s.voice_session, s.data.as_bytes(), wall, &mut acts);
            }
            HostInput::Signal(s) => self.keep_early(s.voice_session, s.data.as_bytes()),
            // Deafened, this stay installs no peer's keys: a hosted bot's never reach the
            // host's memory unwrapped, and a member that undeafens gets the next epoch.
            HostInput::Keys(_) if self.deafened() => {}
            HostInput::Keys(k) => {
                match self.keys.accept(
                    &k.voice_session,
                    k.sender_keys.as_bytes(),
                    k.wrapped.as_bytes(),
                ) {
                    Ok(epoch) => {
                        // Its key is here: nothing to ask for, until a frame says otherwise.
                        self.missing.remove(&k.voice_session);
                        if let Some(peer) = self.peers.get(&k.voice_session) {
                            acts.push(Act::Tell {
                                session: k.voice_session,
                                member: peer.member,
                                signal: Signal::Keyed { epoch },
                            });
                        }
                    }
                    // The same epoch again: an answer to a request that crossed the original.
                    Err(VoiceError::StaleEpoch) => {}
                    Err(e) => acts.push(Act::Event(VoiceEvent::Warning(format!(
                        "a participant's keys were refused ({e})"
                    )))),
                }
            }
            HostInput::KeysRequest(r) => self.answer(&r, &mut acts),
        }
        acts
    }

    /// A peer asks for the sealing epoch again: its own entry is resent as it was, if that
    /// epoch was wrapped to it, it still listens, and it has not had its answers.
    pub(super) fn answer(&mut self, r: &VoiceKeysRequest, acts: &mut Vec<Act>) {
        let known = self
            .peers
            .get(&r.voice_session)
            .is_some_and(|p| p.member == r.from && p.listens);
        let Some(body) = known.then(|| self.keys.resend(&r.voice_session)).flatten() else {
            return;
        };
        let count = match self.answered.get(&r.voice_session) {
            Some(&(epoch, n)) if epoch == body.epoch => n,
            _ => 0,
        };
        if count >= ANSWERS_PER_EPOCH {
            return;
        }
        self.answered
            .insert(r.voice_session, (body.epoch, count + 1));
        acts.push(Act::Keys(body));
    }

    /// Forgets what this stay noted of `session`'s keys.
    pub(super) fn forget(&mut self, session: &VoiceSessionId) {
        self.missing.remove(session);
        self.asked.remove(session);
        self.answered.remove(session);
    }

    /// The peers whose keys are to be asked for at `wall`, and when the next one is.
    pub(super) fn requests_due(&self, wall: u64) -> (Vec<VoiceSessionId>, Option<u64>) {
        let mut due = Vec::new();
        let mut next: Option<u64> = None;
        for (session, since) in &self.missing {
            if !self.plays(session) {
                continue;
            }
            let after_ask = self
                .asked
                .get(session)
                .map_or(0, |asked| asked + REQUEST_EVERY_MS);
            let at = (since + KEY_MISSING_MS).max(after_ask);
            if at <= wall {
                due.push(*session);
            } else {
                next = Some(next.map_or(at, |n| n.min(at)));
            }
        }
        (due, next)
    }

    /// A peer's sealed signal: it must open under the peer's verified key package and member
    /// key, for this stay. `Keyed` is the stay's; the rest goes to the peer's connection.
    pub(super) fn on_signal(
        &mut self,
        session: VoiceSessionId,
        data: &[u8],
        wall: u64,
        acts: &mut Vec<Act>,
    ) {
        let payload = match self.keys.open_signal(&session, data) {
            Ok(payload) => payload,
            // The same signal again: a retry the host relayed twice.
            Err(VoiceError::Replay) => return,
            Err(e) => {
                return acts.push(Act::Event(VoiceEvent::Warning(format!(
                    "a participant's signal was refused ({e})"
                ))));
            }
        };
        match Signal::decode(&payload) {
            Some(Signal::Keyed { epoch }) => self.keyed(session, epoch, wall, acts),
            Some(signal) => acts.push(Act::Signal(session, signal)),
            None => acts.push(warning("a signal did not decode")),
        }
    }

    /// `session` installed this member's `epoch`.
    pub(super) fn keyed(
        &mut self,
        session: VoiceSessionId,
        epoch: u32,
        wall: u64,
        acts: &mut Vec<Act>,
    ) {
        if let Some(p) = self.pending.as_mut()
            && p.epoch == epoch
        {
            p.waiting.remove(&session);
        }
        if let Some(late) = self.late.as_mut()
            && late.epoch == epoch
            && late.waiting.remove(&session)
        {
            self.hears.insert(session);
            if late.waiting.is_empty() {
                self.late = None;
            }
        }
        self.activate_if_ready(wall, acts);
    }

    /// `signal` for `session`'s peer, sealed to its key package and signed (`voice.signal`
    /// `data`). The text of an error names no key or address.
    pub(crate) fn seal_signal(
        &mut self,
        session: &VoiceSessionId,
        signal: &Signal,
    ) -> Result<Vec<u8>, String> {
        let payload = signal
            .encode()
            .ok_or_else(|| "a signal was too large to send".to_owned())?;
        self.keys
            .seal_signal(session, &payload)
            .map_err(|e| format!("a signal could not be sealed ({e})"))
    }

    /// A peer's mute, deafen or `SPEAK` changed: its audio plays or not from now on. Deafened,
    /// it hears nothing more and the next epoch leaves it out; undeafened, the next epoch is
    /// wrapped to it too. Either rekey waits for a pending epoch, as a join's does.
    pub(super) fn peer_updated(&mut self, p: &VoiceParticipant, wall: u64, acts: &mut Vec<Act>) {
        let Some(peer) = self.peers.get_mut(&p.voice_session) else {
            return;
        };
        peer.audible = audible(p);
        let now = listens(p);
        if peer.listens == now {
            return;
        }
        peer.listens = now;
        self.keys.set_listening(&p.voice_session, now);
        if !now {
            self.stop_hearing(&p.voice_session);
        }
        self.rekey(wall, false, acts);
        self.activate_if_ready(wall, acts);
    }

    /// `session` hears nothing more: no frames, and the pending epoch neither waits for it
    /// nor seals for it. Returns whether it had the sealing epoch.
    pub(super) fn stop_hearing(&mut self, session: &VoiceSessionId) -> bool {
        let mut had = self.hears.remove(session);
        if let Some(late) = self.late.as_mut() {
            had |= late.waiting.remove(session);
            if late.waiting.is_empty() {
                self.late = None;
            }
        }
        if let Some(p) = self.pending.as_mut() {
            p.recipients.remove(session);
            p.waiting.remove(session);
        }
        had
    }

    /// A pending epoch seals once its wait is over, whoever said they have it, and the sealing
    /// epoch's late peers hear.
    pub(crate) fn on_time(&mut self, wall: u64) -> Vec<Act> {
        let mut acts = Vec::new();
        if self.late.as_ref().is_some_and(|l| l.deadline <= wall)
            && let Some(late) = self.late.take()
        {
            self.hears.extend(late.waiting);
        }
        if self.pending.as_ref().is_some_and(|p| p.deadline <= wall) {
            self.activate(wall, &mut acts);
        }
        if let Some((at, forced)) = self.due
            && at <= wall
        {
            self.due = None;
            self.rekey(wall, forced, &mut acts);
            self.activate_if_ready(wall, &mut acts);
        }
        let (requests, _) = self.requests_due(wall);
        for session in requests {
            if let Some(peer) = self.peers.get(&session) {
                self.asked.insert(session, wall);
                acts.push(Act::RequestKeys(peer.member));
            }
        }
        acts
    }

    /// The pending epoch seals once every peer it was made for has it; a forced one once the
    /// peers that hear have it.
    pub(super) fn activate_if_ready(&mut self, wall: u64, acts: &mut Vec<Act>) {
        if self
            .pending
            .as_ref()
            .is_some_and(|p| p.waiting.is_empty() || (p.forced && p.heard_by(&self.hears)))
        {
            self.activate(wall, acts);
        }
    }

    /// The pending epoch seals, for the peers it was made for that have it (all of them once
    /// its wait is over; the others hear once they say so); a deferred rekey follows.
    pub(super) fn activate(&mut self, wall: u64, acts: &mut Vec<Act>) {
        let Some(mut p) = self.pending.take() else {
            return;
        };
        self.keys.activate();
        if p.deadline <= wall {
            p.waiting.clear();
        }
        self.hears = p.recipients.difference(&p.waiting).copied().collect();
        self.late = (!p.waiting.is_empty()).then_some(p);
        if std::mem::take(&mut self.deferred) {
            self.rekey(wall, false, acts);
        }
    }

    /// Whether frames go to `session`: the sealing epoch was made for it.
    pub(crate) fn sends_to(&self, session: &VoiceSessionId) -> bool {
        self.hears.contains(session)
    }

    /// When [`on_time`](Self::on_time) has something to do.
    #[cfg_attr(
        target_arch = "wasm32",
        allow(dead_code, reason = "the browser stay runs on the client's tick")
    )]
    pub(crate) fn next_deadline(&self) -> Option<u64> {
        // At wall 0 nothing counts as due yet, so this is the earliest request to make.
        let (_, request) = self.requests_due(0);
        [self.pending.as_ref(), self.late.as_ref()]
            .into_iter()
            .flatten()
            .map(|p| p.deadline)
            .chain(self.due.map(|(at, _)| at))
            .chain(request)
            .min()
    }

    pub(crate) fn set_self(&mut self, mute: Option<bool>, deaf: Option<bool>) {
        self.self_mute = mute.unwrap_or(self.self_mute);
        self.self_deaf = deaf.unwrap_or(self.self_deaf) || self.never_listen;
    }

    /// `frame` sealed for every peer; `None` while muted or before the first epoch is active.
    pub(crate) fn seal(&mut self, frame: &[u8]) -> Option<Vec<u8>> {
        if !self.can_send() {
            return None;
        }
        self.keys.seal(frame).ok()
    }

    /// Whether `session`'s frames are played: this stay is not deafened, and the peer is
    /// neither server-muted nor without `SPEAK`.
    pub(crate) fn plays(&self, session: &VoiceSessionId) -> bool {
        !self.deafened() && self.peers.get(session).is_some_and(|p| p.audible)
    }

    /// A frame from `session`, opened, and who sent it; `None` when it is not played
    /// ([`Self::plays`]), or for a frame that does not open. A frame whose key this stay
    /// lacks starts the wait before the peer is asked for its keys ([`KEY_MISSING_MS`]).
    pub(crate) fn open(
        &mut self,
        session: &VoiceSessionId,
        data: &[u8],
        wall: u64,
    ) -> Option<(MemberId, Vec<u8>)> {
        if !self.plays(session) {
            return None;
        }
        let member = self.peers.get(session)?.member;
        match self.keys.open(session, data) {
            Ok(frame) => {
                self.missing.remove(session);
                Some((member, frame))
            }
            Err(VoiceError::UnknownKid) => {
                self.missing.entry(*session).or_insert(wall);
                None
            }
            Err(_) => None,
        }
    }

    /// Whom `session` belongs to, while it is a peer.
    #[cfg_attr(
        not(target_arch = "wasm32"),
        allow(dead_code, reason = "the browser transport's; str0m keeps its own")
    )]
    pub(crate) fn member(&self, session: &VoiceSessionId) -> Option<MemberId> {
        self.peers.get(session).map(|p| p.member)
    }

    pub(super) fn add_peer(&mut self, p: &VoiceParticipant, acts: &mut Vec<Act>) -> bool {
        match self.keys.add(p) {
            Ok(true) => {
                let peer = Peer::of(p);
                self.keys.set_listening(&p.voice_session, peer.listens);
                self.peers.insert(p.voice_session, peer);
                true
            }
            Ok(false) => false,
            Err(e) => {
                acts.push(Act::Event(refusal(p.member_id, e)));
                false
            }
        }
    }

    pub(super) fn keep_early(&mut self, session: VoiceSessionId, sealed: &[u8]) {
        if !self.early.contains_key(&session) && self.early.len() >= EARLY_SESSIONS {
            return;
        }
        let list = self.early.entry(session).or_default();
        if list.len() < EARLY_SIGNALS {
            list.push(sealed.to_vec());
        }
    }

    /// Makes the next epoch if the peers changed. While one is pending, a join waits for it
    /// (`urgent` false); a leave does not.
    pub(super) fn rekey(&mut self, wall: u64, urgent: bool, acts: &mut Vec<Act>) {
        if !self.keys.needs_rekey() {
            return;
        }
        if self.pending.is_some() && !urgent {
            self.deferred = true;
            return;
        }
        // An epoch for somebody waits until COALESCE_MS after the last one sent; whatever
        // changes meanwhile goes into it. One for nobody sends nothing and is made at once,
        // and so does a leave over a pending epoch: that epoch went to the leaver, and must be
        // replaced before it seals.
        let sends = self.peers.values().any(|p| p.listens);
        let over_pending = urgent && self.pending.is_some();
        if let Some(at) = self.last_sent.map(|t| t + COALESCE_MS)
            && sends
            && !over_pending
            && wall < at
        {
            let forced = urgent || self.due.is_some_and(|(_, f)| f);
            self.due = Some((at, forced));
            return;
        }
        self.due = None;
        self.deferred = false;
        match self.keys.rekey(wall) {
            Ok((epoch, body)) => {
                match body {
                    Some(body) => {
                        self.last_sent = Some(wall);
                        acts.push(Act::Keys(body));
                        let recipients: BTreeSet<VoiceSessionId> = self
                            .peers
                            .iter()
                            .filter(|(_, p)| p.listens)
                            .map(|(s, _)| *s)
                            .collect();
                        self.pending = Some(Pending {
                            epoch,
                            waiting: recipients.clone(),
                            recipients,
                            deadline: wall + ACTIVATE_WITHIN_MS,
                            forced: urgent,
                        });
                    }
                    None => {
                        self.keys.activate();
                        self.pending = None;
                        self.hears.clear();
                        self.late = None;
                    }
                }
                acts.push(Act::Event(VoiceEvent::Rekeyed(epoch)));
            }
            Err(e) => acts.push(Act::Event(VoiceEvent::Warning(format!(
                "rekey failed: {e}"
            )))),
        }
    }
}

pub(super) fn warning(text: &str) -> Act {
    Act::Event(VoiceEvent::Warning(text.into()))
}

/// What the application hears about a participant that was skipped.
pub(crate) fn refusal(member: MemberId, e: AddError) -> VoiceEvent {
    match e {
        AddError::Missing => VoiceEvent::Warning(
            "a participant came without a key package or member key; skipped".into(),
        ),
        AddError::Refused(e) => VoiceEvent::Warning(format!(
            "a participant's key package was refused ({e}); skipped"
        )),
        AddError::KeyChanged => VoiceEvent::KeyChanged { member },
        AddError::Unpinned(e) => VoiceEvent::Warning(format!(
            "a participant's key could not be pinned ({e}); skipped"
        )),
    }
}

/// A participant as the application sees it: the key material stays in the session.
pub(crate) fn public(mut p: VoiceParticipant) -> VoiceParticipant {
    p.key_package = None;
    p.member_public_key = None;
    p
}
