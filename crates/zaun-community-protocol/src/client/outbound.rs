//! Building command envelopes (§7.1) and framing them (§5.1).

use serde_json::value::RawValue;
use zeroize::{Zeroize, Zeroizing};

use super::ClientError;
use crate::command::Body;
use crate::envelope::{CommandEnvelope, command_limit};
use crate::framing::{self, FragId};
use crate::ids::{ChannelId, CommunityId, RequestId};

/// Validates `body` (§12) and serialises its envelope once. The returned text is what every
/// retry sends, so the `body` JSON stays byte-identical (§7.3).
///
/// # Errors
/// [`ClientError::InvalidBody`], [`ClientError::Serialize`] or [`ClientError::TooLarge`].
pub(super) fn envelope_text<B: Body>(
    body: &B,
    request_id: Option<RequestId>,
    community: Option<CommunityId>,
    channel: Option<ChannelId>,
) -> Result<Zeroizing<String>, ClientError> {
    body.validate().map_err(ClientError::InvalidBody)?;
    let body_text = serde_json::to_string(body).map_err(|_| ClientError::Serialize)?;
    // `from_string` keeps the allocation; on failure serde_json drops it unzeroized, but our
    // own serialisation always yields valid JSON.
    let raw = RawValue::from_string(body_text).map_err(|_| ClientError::Serialize)?;
    let envelope = CommandEnvelope::new(B::NAME, request_id, community, channel, raw);
    let text = serde_json::to_string(&envelope).map(Zeroizing::new);
    let mut raw_body: Box<str> = envelope.body.into();
    raw_body.zeroize();
    let text = text.map_err(|_| ClientError::Serialize)?;
    let limit = command_limit(B::NAME);
    if text.len() > limit {
        return Err(ClientError::TooLarge {
            len: text.len(),
            limit,
        });
    }
    Ok(text)
}

/// Frames an envelope text under `budget` with a fresh fragment id (§5.1).
///
/// # Errors
/// [`ClientError::Frame`] or [`ClientError::Rng`].
pub(super) fn frame(text: &str, budget: usize) -> Result<Vec<String>, ClientError> {
    let id = FragId::random()?;
    Ok(framing::encode(text, budget, id)?.into_messages())
}
