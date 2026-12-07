//! A command made ready to send before (and independently of) a session: its `request_id`
//! and exact envelope text, so it can be stored durably and sent, or sent again after a
//! restart, byte for byte (§7.3). The outbox of an application's pending actions keeps these.

use std::fmt;

use zeroize::Zeroizing;

use super::ClientError;
use super::outbound::envelope_text;
use crate::command::{Body, Command};
use crate::envelope::{CommandEnvelope, parse_command};
use crate::ids::{ChannelId, CommunityId, RequestId};

/// A validated, serialised command with its own `request_id`.
#[derive(Clone)]
pub struct Prepared {
    /// Its correlation id, which every send keeps.
    pub request_id: RequestId,
    /// The command type.
    pub kind: &'static str,
    /// The envelope's community.
    pub community: Option<CommunityId>,
    /// The envelope text, sent as is.
    pub text: Zeroizing<String>,
}

impl fmt::Debug for Prepared {
    /// Shows no text: it may hold the user's words.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Prepared")
            .field("request_id", &self.request_id)
            .field("kind", &self.kind)
            .finish_non_exhaustive()
    }
}

impl Prepared {
    /// Validates and serialises `body` (§12) with a fresh `request_id`.
    ///
    /// # Errors
    /// [`ClientError::WrongKind`] for a signal (it has no `request_id` and is never stored),
    /// or a body, size or RNG error.
    pub fn new<B: Body>(
        body: &B,
        community: Option<CommunityId>,
        channel: Option<ChannelId>,
    ) -> Result<Self, ClientError> {
        if B::NAME.starts_with("signal.") {
            return Err(ClientError::WrongKind(B::NAME));
        }
        let request_id = RequestId::random()?;
        let text = envelope_text(body, Some(request_id), community, channel)?;
        Ok(Self {
            request_id,
            kind: B::NAME,
            community,
            text,
        })
    }

    /// Reads back a stored envelope text (`None` when it is not a command with a
    /// `request_id`).
    #[must_use]
    pub fn parse(text: &str) -> Option<Self> {
        let env = parse_command(text, None).ok()?;
        let kind = Command::NAMES.iter().find(|n| **n == env.kind)?;
        Some(Self {
            request_id: env.request_id?,
            kind,
            community: env.community_id,
            text: Zeroizing::new(text.to_owned()),
        })
    }

    /// The same command under a new `request_id`: for a user's retry of one that failed for
    /// good, which the host must run as new (§7.3).
    ///
    /// # Errors
    /// [`ClientError::Serialize`] or an RNG error.
    pub fn renewed(&self) -> Result<Self, ClientError> {
        let mut env: CommandEnvelope =
            parse_command(&self.text, None).map_err(|_| ClientError::Serialize)?;
        let request_id = RequestId::random()?;
        env.request_id = Some(request_id);
        let text = serde_json::to_string(&env).map_err(|_| ClientError::Serialize)?;
        Ok(Self {
            request_id,
            kind: self.kind,
            community: self.community,
            text: Zeroizing::new(text),
        })
    }
}
