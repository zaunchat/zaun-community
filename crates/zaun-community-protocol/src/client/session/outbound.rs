//! Sending: hello, commands, signals, resume, acks and retries.

use super::{Session, SessionState};
use crate::client::ClientError;
use crate::client::outbound::{envelope_text, frame};
use crate::client::pending::{Origin, Pending};
use crate::command::Body;
use crate::command::session::{Hello, Versions};
use crate::crypto;
use crate::ids::{ChannelId, CommunityId, DescriptorHash, Nonce, RequestId};

/// `type` prefix of ephemeral signals (§10.5).
const SIGNAL_PREFIX: &str = "signal.";

impl Session {
    /// Sends `session.hello` with a fresh nonce (§6.2). Call it first, and again after every
    /// reconnect; commands then wait for the new welcome and are resent after it (§6.3). A
    /// bound session sends `sync.resume` right behind it.
    ///
    /// SPEC: `community_id` is "unbound only"; it is sent when the session has no binding
    /// and is `null` otherwise.
    ///
    /// # Errors
    /// [`ClientError::Failed`] after a failed welcome (§6.2: use a new [`Session`]),
    /// [`ClientError::Rng`] or a framing error.
    pub fn hello(&mut self, now_ms: u64) -> Result<RequestId, ClientError> {
        if let SessionState::Failed(e) = &self.state {
            return Err(ClientError::Failed(e.clone()));
        }
        let nonce = Nonce::random()?;
        let body = Hello {
            versions: Versions {
                min: self.config.versions.min,
                max: self.config.versions.max,
            },
            client_nonce: nonce,
            capabilities: self.config.capabilities.clone(),
            community_id: self.config.community_id.filter(|_| self.binding.is_none()),
            held_descriptor: self.held_descriptor(),
        };
        self.pending.remove_where(|o| matches!(o, Origin::Hello(_)));
        self.pending.clear_early();
        // A new session resumes from the cursors; a refused ack's retry is not held over
        // (its channels stay marked for the next ack).
        self.ack_retry_ms = None;
        self.rehello_at = None;
        let id = self.submit(&body, None, None, Origin::Hello(nonce), now_ms)?;
        self.hello_sent = Some((id, nonce));
        self.held_sent = body.held_descriptor;
        self.state = SessionState::AwaitingWelcome;
        self.welcome = None;
        self.resume_behind_hello(now_ms)?;
        Ok(id)
    }

    /// The hash of the held pair's descriptor, named in a hello that concerns a community.
    fn held_descriptor(&self) -> Option<DescriptorHash> {
        let (descriptor, _) = self.config.held_pair.as_ref()?;
        self.community_id()
            .map(|_| DescriptorHash::from_bytes(crypto::content_hash(&descriptor.bytes)))
    }

    /// Sends a command (§7.1) and tracks it for retries with the same `request_id` and
    /// byte-identical body (§7.3). The body is validated first (§12).
    ///
    /// # Errors
    /// [`ClientError::NotReady`] before a verified welcome, [`ClientError::Failed`] after a
    /// failed one, [`ClientError::WrongCommunity`], [`ClientError::WrongKind`] for a signal,
    /// or a body, size, framing or RNG error.
    pub fn send<B: Body>(
        &mut self,
        body: &B,
        community: Option<CommunityId>,
        channel: Option<ChannelId>,
        now_ms: u64,
    ) -> Result<RequestId, ClientError> {
        self.check_ready(community)?;
        if B::NAME.starts_with(SIGNAL_PREFIX) {
            return Err(ClientError::WrongKind(B::NAME));
        }
        self.submit(body, community, channel, Origin::User, now_ms)
    }

    /// Sends a read-only sync command (`sync.snapshot`, `sync.resume`, `sync.events`) right
    /// behind the hello of a bound session, without waiting for the welcome (§6.3 "Pipelined
    /// resumption"): the host runs the connection's commands in order, so it answers after the
    /// welcome. The answer is reported only once the welcome verified. After the welcome this
    /// is [`Session::send`].
    ///
    /// # Errors
    /// As [`Session::send`]; [`ClientError::NotReady`] for another command, or before a hello
    /// or without a binding.
    pub fn send_behind_hello<B: Body>(
        &mut self,
        body: &B,
        now_ms: u64,
    ) -> Result<RequestId, ClientError> {
        let community = self.community_id();
        if self.state == SessionState::Ready {
            return self.send(body, community, None, now_ms);
        }
        let read_only = [
            <crate::command::sync::Snapshot as Body>::NAME,
            <crate::command::sync::Resume as Body>::NAME,
            <crate::command::sync::Events as Body>::NAME,
        ];
        if self.state != SessionState::AwaitingWelcome
            || self.binding.is_none()
            || !read_only.contains(&B::NAME)
        {
            return Err(ClientError::NotReady);
        }
        let id = self.submit(body, community, None, Origin::User, now_ms)?;
        if let Some(p) = self.pending.get_mut(&id) {
            p.early = true;
        }
        Ok(id)
    }

    /// Sends an ephemeral signal (`signal.*`): `request_id: null`, no response, no retry
    /// (§10.5).
    ///
    /// # Errors
    /// As [`Session::send`]; [`ClientError::WrongKind`] for a non-signal body.
    pub fn send_signal<B: Body>(
        &mut self,
        body: &B,
        community: Option<CommunityId>,
        channel: Option<ChannelId>,
    ) -> Result<(), ClientError> {
        self.check_ready(community)?;
        if !B::NAME.starts_with(SIGNAL_PREFIX) {
            return Err(ClientError::WrongKind(B::NAME));
        }
        let text = envelope_text(body, None, community, channel)?;
        self.transmit.extend(frame(&text, self.config.text_budget)?);
        Ok(())
    }

    /// Sends `sync.resume` for every tracked stream (§10.3), in chunks of 100 channels. Call
    /// it after the welcome of a reconnect (§6.3).
    ///
    /// # Errors
    /// As [`Session::send`].
    pub fn resume_request(&mut self, now_ms: u64) -> Result<Vec<RequestId>, ClientError> {
        let community = self.community_id();
        self.check_ready(community)?;
        let mut ids = Vec::new();
        for body in self.cursors.resume_bodies() {
            ids.push(self.submit(&body, community, None, Origin::Resume, now_ms)?);
            self.resumes_in_flight += 1;
            self.stats.resumes += 1;
        }
        Ok(ids)
    }

    /// Sends a `sync.events` the session itself needs, tracked like a resume.
    pub(super) fn submit_resume(
        &mut self,
        body: &crate::command::sync::Events,
        now_ms: u64,
    ) -> Result<RequestId, ClientError> {
        let community = self.community_id();
        self.check_ready(community)?;
        self.stats.resumes += 1;
        self.submit(body, community, None, Origin::Resume, now_ms)
    }

    pub(super) fn check_ready(&self, community: Option<CommunityId>) -> Result<(), ClientError> {
        match &self.state {
            SessionState::Ready => {}
            SessionState::Failed(e) => return Err(ClientError::Failed(e.clone())),
            SessionState::Idle | SessionState::AwaitingWelcome => {
                return Err(ClientError::NotReady);
            }
        }
        match (self.binding, community) {
            (Some(b), Some(c)) if b.community_id != c => Err(ClientError::WrongCommunity),
            _ => Ok(()),
        }
    }

    /// Serialises once, frames, queues and records a tracked request.
    pub(super) fn submit<B: Body>(
        &mut self,
        body: &B,
        community: Option<CommunityId>,
        channel: Option<ChannelId>,
        origin: Origin,
        now_ms: u64,
    ) -> Result<RequestId, ClientError> {
        let id = RequestId::random()?;
        let text = envelope_text(body, Some(id), community, channel)?;
        let sent = Sent {
            kind: B::NAME,
            community,
            origin,
            first_ms: now_ms,
        };
        self.submit_text(id, text, sent, now_ms)?;
        Ok(id)
    }

    /// Frames and queues `text` (request `id`) and records it for retries.
    pub(super) fn submit_text(
        &mut self,
        id: RequestId,
        text: zeroize::Zeroizing<String>,
        sent: Sent,
        now_ms: u64,
    ) -> Result<(), ClientError> {
        // Silent past the host's activity window: catch up first, in the same flush, so the
        // host reads the resume before the command (§10.5).
        let origin = sent.origin;
        if !matches!(origin, Origin::Hello(_) | Origin::Resume) && self.silent_too_long(now_ms) {
            self.resume_request(now_ms)?;
        }
        self.transmit.extend(frame(&text, self.config.text_budget)?);
        self.sent_ms = Some(now_ms);
        // A due ack goes with the command, in the same flush (§10.5).
        if self.state == SessionState::Ready
            && !matches!(origin, Origin::Hello(_))
            && self.ack_retry_ms.is_none()
            && self.ack.due(now_ms)
        {
            self.send_acks()?;
        }
        let pending = Pending {
            kind: sent.kind,
            community: sent.community,
            text,
            origin,
            first_ms: sent.first_ms,
            attempt: 1,
            next_ms: self.config.retry.next_at(now_ms, 1, None),
            refused: false,
            early: false,
        };
        self.pending.insert(id, pending);
        Ok(())
    }
}

/// What a tracked request is, besides its text.
#[derive(Debug, Clone, Copy)]
pub(super) struct Sent {
    pub(super) kind: &'static str,
    pub(super) community: Option<CommunityId>,
    pub(super) origin: Origin,
    /// When it was first sent: the give-up time counts from here (§7.3).
    pub(super) first_ms: u64,
}

/// Sends a [`Command`](crate::command::Command) through [`Session::send`] or
/// [`Session::send_signal`] by its type.
struct SendVisitor<'a> {
    session: &'a mut Session,
    community: Option<CommunityId>,
    channel: Option<ChannelId>,
    now_ms: u64,
}

impl crate::command::BodyVisitor for SendVisitor<'_> {
    type Output = Result<Option<RequestId>, ClientError>;
    fn visit<B: Body>(self, body: &B) -> Self::Output {
        if B::NAME.starts_with(SIGNAL_PREFIX) {
            self.session
                .send_signal(body, self.community, self.channel)
                .map(|()| None)
        } else {
            self.session
                .send(body, self.community, self.channel, self.now_ms)
                .map(Some)
        }
    }
}

impl Session {
    /// Sends a command known only at run time (a bot's, an application's raw command):
    /// [`Session::send`], or [`Session::send_signal`] for a `signal.*` (no request id).
    ///
    /// # Errors
    /// As [`Session::send`].
    pub fn send_command(
        &mut self,
        command: &crate::command::Command,
        community: Option<CommunityId>,
        channel: Option<ChannelId>,
        now_ms: u64,
    ) -> Result<Option<RequestId>, ClientError> {
        command.visit(SendVisitor {
            session: self,
            community,
            channel,
            now_ms,
        })
    }
}
