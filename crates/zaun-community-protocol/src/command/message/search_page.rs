//! The `message.search` response (§8.5).

use crate::prelude::*;

use crate::command::object::Message;

/// `message.search` response.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SearchPage {
    /// The page, in the requested order.
    pub hits: Vec<SearchHit>,
    /// Matches in all: exact up to `SEARCH_TOTAL_CAP` (1 000); with `total_capped`, more
    /// than that ("1000+").
    pub total: u32,
    /// More than `total` match.
    pub total_capped: bool,
    /// The `cursor` of the next page; absent on the last.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next: Option<String>,
}

/// One match: the message, its readable neighbours in its channel and where the text matched.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SearchHit {
    /// The message; its channel is `message.channel_id`.
    pub message: Message,
    /// The readable message just before it in its channel, when there is one and it fits.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub before: Option<Message>,
    /// The readable message just after it in its channel, when there is one and it fits.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub after: Option<Message>,
    /// Where the search's words occur in `message.content`: sorted `[start, end)` ranges
    /// in Unicode scalar values, at most 32.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub highlights: Vec<[u32; 2]>,
}
