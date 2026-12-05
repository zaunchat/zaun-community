//! One participant's view of a voice channel's keys: its own epochs and every peer's.
//!
//! The caller drives it from roster events: [`GroupKeys::add_peer`] and
//! [`GroupKeys::remove_peer`] on joins and leaves, then [`GroupKeys::rekey`] (sent through the
//! host) and [`GroupKeys::activate`] once peers have had time to install the new key (RFC 9605
//! §4.4.1). Until activation the old key stays in use, so a leaver can read frames for that
//! short delay and no longer.
//!
//! A peer that does not listen (deafened, as a hosted bot always is) keeps sending, but is
//! wrapped nothing: [`GroupKeys::set_listening`] takes it out of every later epoch, and puts
//! it back, each change calling for a rekey. Its frames still open, since it still speaks.

use std::collections::BTreeMap;
use std::fmt;

use zeroize::Zeroizing;

use super::identity::VoiceIdentity;
use super::package::{KeyPackage, PackageExpectation, SignedKeyPackage};
use super::sender::{
    RecipientEntry, SenderKey, SenderKeys, SenderKeysExpectation, WrapContext, WrappedKey,
};
use super::session::VoiceSessionId;
use super::sframe::{FrameOpener, FrameSealer, Header, ReplayWindow, kid_for, session_tag};
use super::signal::SignalRoute;
use super::{MAX_RECIPIENTS, VoiceError};
use crate::crypto::SecretKey;
use crate::ids::{ChannelId, CommunityId, MemberId};
use crate::keys::PublicKey;

struct Peer {
    member_id: MemberId,
    member_key: PublicKey,
    package: SignedKeyPackage,
    /// Whether this participant's epochs are wrapped to it.
    listens: bool,
    current: Option<(u32, FrameOpener)>,
    previous: Option<(u32, FrameOpener)>,
    /// Signals to it: the route and the next counter.
    to_it: SignalRoute,
    sent: u64,
    /// Signals from it: the route and the counters seen.
    from_it: SignalRoute,
    seen: ReplayWindow,
}

impl Peer {
    fn opener(&mut self, kid: u64) -> Option<&mut FrameOpener> {
        [self.current.as_mut(), self.previous.as_mut()]
            .into_iter()
            .flatten()
            .map(|(_, o)| o)
            .find(|o| o.kid() == kid)
    }
}

/// One recipient's share of a [`Rekey`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RekeyTarget {
    /// The recipient.
    pub member_id: MemberId,
    /// The recipient's voice session.
    pub voice_session: VoiceSessionId,
    /// Its wrapped key; it also needs [`Rekey::sender_keys`].
    pub wrapped: WrappedKey,
}

/// What a rekey sends: one signed sender-keys message for everyone and one wrapped key each.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rekey {
    /// The new epoch.
    pub epoch: u32,
    /// The signed `VoiceSenderKeys`, wire form (the same for every recipient).
    pub sender_keys: Vec<u8>,
    /// The wrapped keys, one per current peer that listens.
    pub targets: Vec<RekeyTarget>,
}

/// A participant's key state for one voice session.
pub struct GroupKeys {
    community_id: CommunityId,
    channel_id: ChannelId,
    member_id: MemberId,
    min_suite: u8,
    identity: VoiceIdentity,
    own: SignedKeyPackage,
    last_epoch: Option<u32>,
    active: Option<FrameSealer>,
    pending: Option<FrameSealer>,
    peers: BTreeMap<VoiceSessionId, Peer>,
    needs_rekey: bool,
}

impl GroupKeys {
    /// Starts a voice session: a fresh voice session id and X-Wing key pair, and the key
    /// package signed by `member_key`.
    ///
    /// # Errors
    /// [`VoiceError::Rng`] or [`VoiceError::Signed`].
    pub fn new(
        member_key: &SecretKey,
        community_id: CommunityId,
        channel_id: ChannelId,
        member_id: MemberId,
        min_suite: u8,
        created_at: u64,
    ) -> Result<Self, VoiceError> {
        let identity = VoiceIdentity::generate()?;
        let session = VoiceSessionId::random()?;
        let own = KeyPackage::create(
            member_key,
            &identity,
            community_id,
            channel_id,
            member_id,
            session,
            created_at,
        )?;
        Ok(Self {
            community_id,
            channel_id,
            member_id,
            min_suite,
            identity,
            own,
            last_epoch: None,
            active: None,
            pending: None,
            peers: BTreeMap::new(),
            needs_rekey: true,
        })
    }

    /// This participant's voice session.
    #[must_use]
    pub const fn voice_session(&self) -> VoiceSessionId {
        self.own.package().voice_session
    }

    /// This participant's signed key package (send its [`SignedKeyPackage::to_wire`]).
    #[must_use]
    pub const fn key_package(&self) -> &SignedKeyPackage {
        &self.own
    }

    /// Whether the peer set changed since the last [`Self::rekey`].
    #[must_use]
    pub const fn needs_rekey(&self) -> bool {
        self.needs_rekey
    }

    /// The voice sessions of the current peers.
    pub fn peers(&self) -> impl Iterator<Item = (VoiceSessionId, MemberId)> + '_ {
        self.peers.iter().map(|(s, p)| (*s, p.member_id))
    }

    /// Verifies and adds a peer's key package. `member_key` is the roster's key for
    /// `member_id`. Re-adding the same package is a no-op.
    ///
    /// # Errors
    /// As [`KeyPackage::verify`]; [`VoiceError::Recipients`] beyond [`MAX_RECIPIENTS`] peers;
    /// [`VoiceError::KidCollision`] when its KID tag equals another participant's (the newer
    /// participant rejoins with a new voice session); [`VoiceError::Mismatch`] for a different
    /// package under a known session.
    pub fn add_peer(
        &mut self,
        member_id: MemberId,
        member_key: &PublicKey,
        package_wire: &[u8],
    ) -> Result<VoiceSessionId, VoiceError> {
        let expected = PackageExpectation {
            community_id: self.community_id,
            channel_id: self.channel_id,
            member_id,
            min_suite: self.min_suite,
        };
        let package = KeyPackage::verify(package_wire, member_key, &expected)?;
        let session = package.package().voice_session;
        if let Some(known) = self.peers.get(&session) {
            return if known.package == package {
                Ok(session)
            } else {
                Err(VoiceError::Mismatch("voice_session"))
            };
        }
        if session == self.voice_session() {
            return Err(VoiceError::Mismatch("voice_session"));
        }
        if self.peers.len() >= MAX_RECIPIENTS {
            return Err(VoiceError::Recipients);
        }
        let tag = session_tag(&session);
        if session_tag(&self.voice_session()) == tag
            || self.peers.keys().any(|s| session_tag(s) == tag)
        {
            return Err(VoiceError::KidCollision);
        }
        let to_it = SignalRoute::between(&self.own, &package)?;
        let from_it = SignalRoute::between(&package, &self.own)?;
        self.peers.insert(
            session,
            Peer {
                member_id,
                member_key: member_key.clone(),
                package,
                listens: true,
                current: None,
                previous: None,
                to_it,
                sent: 0,
                from_it,
                seen: ReplayWindow::default(),
            },
        );
        self.needs_rekey = true;
        Ok(session)
    }

    /// Forgets a peer and its keys. Returns whether it was known. A peer that did not listen
    /// holds no epoch it was not already left out of, so its leave calls for no rekey.
    pub fn remove_peer(&mut self, session: &VoiceSessionId) -> bool {
        let gone = self.peers.remove(session);
        self.needs_rekey |= gone.as_ref().is_some_and(|p| p.listens);
        gone.is_some()
    }

    /// Whether `session`'s peer listens, so later epochs are wrapped to it (true when added).
    /// A peer that is deafened must not hold this participant's keys: the host could read
    /// along through one it runs (ADR-0020). Returns whether it changed, which calls for a
    /// rekey: a peer that stopped listening must not get the next epoch, and one that listens
    /// again needs it.
    pub fn set_listening(&mut self, session: &VoiceSessionId, listens: bool) -> bool {
        let Some(peer) = self.peers.get_mut(session) else {
            return false;
        };
        let changed = peer.listens != listens;
        peer.listens = listens;
        self.needs_rekey |= changed;
        changed
    }

    /// Makes the next epoch: a fresh base key wrapped to every listening peer and the signed
    /// sender-keys message. The new key seals only after [`Self::activate`].
    ///
    /// # Errors
    /// [`VoiceError::Exhausted`] after 2^32 epochs; [`VoiceError::Rng`]; HPKE or signing
    /// failures.
    pub fn rekey(&mut self, member_key: &SecretKey, created_at: u64) -> Result<Rekey, VoiceError> {
        let epoch = match self.last_epoch {
            None => 0,
            Some(e) => e.checked_add(1).ok_or(VoiceError::Exhausted)?,
        };
        let key = SenderKey::generate()?;
        let ctx = WrapContext {
            community_id: self.community_id,
            channel_id: self.channel_id,
            sender_member: self.member_id,
            sender_session: self.voice_session(),
            epoch,
        };
        let mut targets = Vec::with_capacity(self.peers.len());
        let mut entries = Vec::with_capacity(self.peers.len());
        for (session, peer) in self.peers.iter().filter(|(_, p)| p.listens) {
            let wrapped = key.wrap_for(&ctx, &peer.package)?;
            entries.push(RecipientEntry {
                member_id: peer.member_id,
                voice_session: *session,
                wrapped_hash: wrapped.hash(),
            });
            targets.push(RekeyTarget {
                member_id: peer.member_id,
                voice_session: *session,
                wrapped,
            });
        }
        let signed = SenderKeys::sign_epoch(member_key, &ctx, entries, created_at)?;
        self.last_epoch = Some(epoch);
        self.pending = Some(FrameSealer::new(&key, kid_for(&ctx.sender_session, epoch)));
        self.needs_rekey = false;
        Ok(Rekey {
            epoch,
            sender_keys: signed.to_wire()?,
            targets,
        })
    }

    /// Switches sealing to the newest epoch. Returns whether there was one waiting.
    pub fn activate(&mut self) -> bool {
        match self.pending.take() {
            Some(sealer) => {
                self.active = Some(sealer);
                true
            }
            None => false,
        }
    }

    /// Seals one of this participant's frames under the active epoch.
    ///
    /// # Errors
    /// [`VoiceError::NoSenderKey`] before the first activation; [`VoiceError::Exhausted`].
    pub fn seal(&mut self, metadata: &[u8], frame: &[u8]) -> Result<Vec<u8>, VoiceError> {
        self.active
            .as_mut()
            .ok_or(VoiceError::NoSenderKey)?
            .seal(metadata, frame)
    }

    /// Installs a peer's epoch key: verifies the sender-keys message under the peer's member
    /// key, checks that `wrapped` is the key it signed for this participant, opens it, and
    /// keeps the peer's previous epoch for frames still in flight.
    ///
    /// # Errors
    /// [`VoiceError::UnknownPeer`], verification errors, [`VoiceError::NotARecipient`],
    /// [`VoiceError::WrappedHash`], [`VoiceError::StaleEpoch`] or [`VoiceError::Unwrap`].
    pub fn accept_sender_keys(
        &mut self,
        from: &VoiceSessionId,
        sender_keys_wire: &[u8],
        wrapped: &[u8],
    ) -> Result<u32, VoiceError> {
        let peer = self.peers.get_mut(from).ok_or(VoiceError::UnknownPeer)?;
        let expected = SenderKeysExpectation {
            community_id: self.community_id,
            channel_id: self.channel_id,
            sender_member: peer.member_id,
            min_suite: self.min_suite,
        };
        let keys = SenderKeys::verify(sender_keys_wire, &peer.member_key, &expected)?;
        let k = keys.keys();
        if k.sender_session != *from {
            return Err(VoiceError::Mismatch("sender_session"));
        }
        let wrapped = WrappedKey::from_bytes(wrapped)?;
        keys.entry_for(&self.own, &wrapped)?;
        if peer.current.as_ref().is_some_and(|(e, _)| k.epoch <= *e) {
            return Err(VoiceError::StaleEpoch);
        }
        let base = SenderKey::unwrap(&self.identity, &keys.wrap_context(), &self.own, &wrapped)?;
        let opener = FrameOpener::new(&base, k.kid);
        peer.previous = peer.current.replace((k.epoch, opener));
        Ok(k.epoch)
    }

    /// Seals a signal for a peer (`voice.signal` `data`), signed with `member_key`; each one
    /// to the same peer takes the next counter. Deafened peers are signalled too: they get no
    /// keys, but still connect.
    ///
    /// # Errors
    /// [`VoiceError::UnknownPeer`], and as [`SignalRoute::seal`].
    pub fn seal_signal(
        &mut self,
        member_key: &SecretKey,
        to: &VoiceSessionId,
        payload: &[u8],
    ) -> Result<Vec<u8>, VoiceError> {
        let peer = self.peers.get_mut(to).ok_or(VoiceError::UnknownPeer)?;
        let sealed = peer
            .to_it
            .seal(member_key, &peer.package, peer.sent, payload)?;
        peer.sent = peer.sent.checked_add(1).ok_or(VoiceError::Exhausted)?;
        Ok(sealed)
    }

    /// Opens a peer's signal: its member key must have signed it, for this participant's
    /// package, and its counter must be new. A counter is recorded only once the signal opened;
    /// up to [`super::REPLAY_WINDOW`] counters may come out of order.
    ///
    /// # Errors
    /// [`VoiceError::UnknownPeer`], [`VoiceError::Replay`] for a counter already seen or too
    /// old, and as [`SignalRoute::open`].
    pub fn open_signal(
        &mut self,
        from: &VoiceSessionId,
        wire: &[u8],
    ) -> Result<Zeroizing<Vec<u8>>, VoiceError> {
        let peer = self.peers.get_mut(from).ok_or(VoiceError::UnknownPeer)?;
        let opened = peer.from_it.open(
            &self.identity,
            &self.own,
            &peer.member_key,
            self.min_suite,
            wire,
        )?;
        peer.seen.check(opened.counter)?;
        peer.seen.mark(opened.counter);
        Ok(opened.payload)
    }

    /// Opens a frame from whichever peer's KID it carries.
    ///
    /// # Errors
    /// [`VoiceError::Header`], [`VoiceError::UnknownKid`], [`VoiceError::Replay`] or
    /// [`VoiceError::Open`].
    pub fn open(
        &mut self,
        metadata: &[u8],
        frame: &[u8],
    ) -> Result<(VoiceSessionId, Vec<u8>), VoiceError> {
        let (header, len) = Header::parse(frame)?;
        for (session, peer) in &mut self.peers {
            if let Some(opener) = peer.opener(header.kid) {
                return opener
                    .open_parsed(header, len, metadata, frame)
                    .map(|p| (*session, p));
            }
        }
        Err(VoiceError::UnknownKid)
    }

    /// Opens a frame that the transport says came from `from`; another peer's KID is refused.
    ///
    /// # Errors
    /// As [`Self::open`], and [`VoiceError::UnknownPeer`].
    pub fn open_from(
        &mut self,
        from: &VoiceSessionId,
        metadata: &[u8],
        frame: &[u8],
    ) -> Result<Vec<u8>, VoiceError> {
        let (header, len) = Header::parse(frame)?;
        let peer = self.peers.get_mut(from).ok_or(VoiceError::UnknownPeer)?;
        peer.opener(header.kid)
            .ok_or(VoiceError::UnknownKid)?
            .open_parsed(header, len, metadata, frame)
    }
}

impl fmt::Debug for GroupKeys {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("GroupKeys")
            .field("voice_session", &self.voice_session())
            .field("last_epoch", &self.last_epoch)
            .field("peers", &self.peers.len())
            .finish_non_exhaustive()
    }
}
