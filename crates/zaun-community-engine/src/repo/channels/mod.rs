//! The `channels` and `channel_history_policies` tables (specification §8.2, ADR-0014).

pub(crate) mod admin;
mod table;
pub(crate) mod text;

pub use table::{
    ChannelRecord, config_json, get, insert, last_restricted_message, list, policy, rev_span,
    typing_text,
};
pub use text::{history_text, kind_text, parse_history};
