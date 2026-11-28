//! The `session.welcome` response: verification and the resend of waiting commands (§6.2,
//! §6.3).

use serde_json::value::RawValue;

use super::{Session, SessionState};
use crate::client::welcome::{Expectation, verify};
use crate::client::{ClientEvent, ProtocolError, Response, WelcomeError, decode_response};
use crate::command::{Body, session};
use crate::envelope::ErrorBody;
use crate::ids::{Nonce, RequestId};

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
            Ok(body) => decode_response::<session::Hello>(body)
                .map_err(|_| WelcomeError::Malformed)
                .and_then(|welcome| {
                    let exp = Expectation {
                        nonce: &nonce,
                        offered: self.config.versions,
                        host: &self.config.host,
                        community: self.community_id(),
                        accepted: self.config.accepted.as_ref(),
                        rotations: &self.config.rotations,
                        now_ms,
                    };
                    verify(welcome, &exp)
                }),
        };
        match outcome {
            Ok(verified) => {
                self.state = SessionState::Ready;
                self.binding = verified.binding;
                if let Some(pair) = &verified.community {
                    self.config.accepted = Some(pair.state().clone());
                }
                out.push(ClientEvent::Welcome(Box::new(verified.clone())));
                self.welcome = Some(verified);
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
}
