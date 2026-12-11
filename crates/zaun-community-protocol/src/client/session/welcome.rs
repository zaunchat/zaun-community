//! The `session.welcome` response: verification and the resend of waiting commands (§6.2,
//! §6.3).

use serde_json::value::RawValue;

use super::{Session, SessionState};
use crate::client::ACK_PROMPT;
use crate::client::ack::Prompt;
use crate::client::welcome::{Expectation, verify};
use crate::client::{ClientEvent, ProtocolError, Response, WelcomeError, decode_response};
use crate::command::{Body, session};
use crate::crypto;
use crate::envelope::ErrorBody;
use crate::ids::{Nonce, RequestId};
use crate::json::SignedJson;

impl Session {
    pub(super) fn on_welcome(
        &mut self,
        id: RequestId,
        result: Result<Box<RawValue>, ErrorBody>,
        nonce: Nonce,
        now_ms: u64,
        out: &mut Vec<ClientEvent>,
    ) {
        let outcome = match &result {
            Err(_) => Err(WelcomeError::Refused),
            Ok(body) => self.verify_welcome(body, &nonce, now_ms),
        };
        match outcome {
            Ok(verified) => {
                self.state = SessionState::Ready;
                self.binding = verified.binding;
                if let Some(pair) = &verified.community {
                    self.config.accepted = Some(pair.state().clone());
                    // The chain that verified, extended by an embedded rotation: the next
                    // descriptor embeds only its own latest rotation (§4.1 field 5).
                    self.config.rotations = pair.chain().links().to_vec();
                    self.config.held_pair =
                        Some((pair.descriptor().to_json(), pair.delegation().to_json()));
                }
                self.ack
                    .set_prompt(self.prompt_cadence(&verified.capabilities));
                let (host, incarnation) = (verified.host_id, verified.incarnation);
                out.push(ClientEvent::Welcome(Box::new(verified.clone())));
                self.welcome = Some(verified);
                self.on_incarnation(host, incarnation, out);
                for command in self.pending.commands() {
                    if let Err(e) = self.resend(&command, now_ms) {
                        out.push(ClientEvent::ProtocolError(ProtocolError::AutoSend(e)));
                    }
                }
            }
            Err(error) => {
                self.state = SessionState::Failed(error.clone());
                out.push(ClientEvent::WelcomeRejected(error));
                if result.is_err() {
                    let kind = <session::Hello as Body>::NAME;
                    let request_id = id;
                    out.push(ClientEvent::Response(Response {
                        request_id,
                        kind,
                        result,
                    }));
                }
            }
        }
    }

    /// The prompt ack cadence when the welcome lists `ack.prompt` (§10.5).
    fn prompt_cadence(&self, capabilities: &[String]) -> Option<Prompt> {
        let c = &self.config;
        (capabilities.iter().any(|x| x == ACK_PROMPT) && c.ack_prompt_messages > 0).then_some(
            Prompt {
                messages: c.ack_prompt_messages,
                ms: c.ack_prompt_ms,
            },
        )
    }

    fn verify_welcome(
        &self,
        body: &RawValue,
        nonce: &Nonce,
        now_ms: u64,
    ) -> Result<crate::client::VerifiedWelcome, WelcomeError> {
        decode_response::<session::Hello>(body)
            .map_err(|_| WelcomeError::Malformed)
            .and_then(|welcome| {
                let exp = Expectation {
                    held: self.held_named(),
                    nonce,
                    offered: self.config.versions,
                    host: &self.config.host,
                    dialled: &self.config.dialled,
                    community: self.community_id(),
                    accepted: self.config.accepted.as_ref(),
                    rotations: &self.config.rotations,
                    now_ms,
                };
                verify(welcome, &exp)
            })
    }

    /// The held pair, when the latest hello named it (§6.2).
    fn held_named(&self) -> Option<&(SignedJson, SignedJson)> {
        let named = self.held_sent?;
        self.config
            .held_pair
            .as_ref()
            .filter(|(descriptor, _)| crypto::content_hash(&descriptor.bytes) == *named.as_bytes())
    }

    /// Another answer to the latest hello, after its first one: the host answered a resend.
    /// A host gives a resend the same challenge only while it still holds the first one; one
    /// that restarted in between (it keeps connection state in memory), or whose challenge
    /// expired, issues a new challenge and expects registrations over that one. So while
    /// unbound the newest verified challenge is kept (§4.4); anything else in it is ignored.
    pub(super) fn on_repeat_welcome(&mut self, id: RequestId, body: Box<RawValue>, now_ms: u64) {
        if self.state != SessionState::Ready || self.binding.is_some() {
            return;
        }
        let Some((hello, nonce)) = self.hello_sent else {
            return;
        };
        if hello != id {
            return;
        }
        if let Ok(verified) = self.verify_welcome(&body, &nonce, now_ms)
            && verified.binding.is_none()
            && let Some(current) = &mut self.welcome
        {
            current.host_challenge = verified.host_challenge;
        }
    }
}
