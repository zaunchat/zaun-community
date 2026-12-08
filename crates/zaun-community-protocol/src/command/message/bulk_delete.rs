//! `message.bulk_delete` (§8.5).

use crate::prelude::*;

use crate::limits::REASON_MAX;

/// The most messages one `message.bulk_delete` names (§12).
pub const BULK_DELETE_COMMAND_MAX: usize = 100;

/// `message.bulk_delete` (§8.5): 1–100 distinct messages of the envelope's channel.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BulkDelete {
    /// The messages, 1–100, no repeats.
    pub message_ids: Vec<MessageId>,
    /// ≤ 512 scalars (audited).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

/// `message.bulk_delete` response.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BulkDeleted {
    /// The messages deleted, in request order; ids that named no live message of the
    /// channel are left out.
    pub message_ids: Vec<MessageId>,
    /// The `messages.bulk_deleted` event's sequence; absent when nothing was deleted.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sequence: Option<u64>,
}

impl Validate for BulkDelete {
    fn validate(&self) -> Result<(), BodyError> {
        if self.message_ids.is_empty() {
            return Err(BodyError::bad("message_ids", "at least one message"));
        }
        check::count(
            "message_ids",
            self.message_ids.len(),
            BULK_DELETE_COMMAND_MAX,
        )?;
        check::unique("message_ids", &self.message_ids)?;
        check::opt_text("reason", self.reason.as_deref(), (0, REASON_MAX))
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn body(n: usize) -> serde_json::Value {
        let ids: Vec<String> = (0..n)
            .map(|i| MessageId::from_slice(&[u8::try_from(i % 256).unwrap_or(0); 16]))
            .map(|id| id.map(|id| id.to_b64()).unwrap_or_default())
            .collect();
        json!({ "message_ids": ids })
    }

    #[test]
    fn one_to_a_hundred_distinct_ids() {
        let parse = |v: serde_json::Value| {
            serde_json::from_value::<BulkDelete>(v)
                .map_err(|_| ())
                .and_then(|b| b.validate().map_err(|_| ()))
        };
        assert!(parse(body(1)).is_ok());
        assert!(parse(body(100)).is_ok());
        assert!(parse(body(0)).is_err());
        assert!(
            parse(json!({"message_ids": [
                MessageId::from_slice(&[1; 16]).map(|i| i.to_b64()).unwrap_or_default(),
                MessageId::from_slice(&[1; 16]).map(|i| i.to_b64()).unwrap_or_default(),
            ]}))
            .is_err()
        );
    }
}
