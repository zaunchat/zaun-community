//! Pre-delivery review (specification §8.13 "Review"): the handler side. `message.send` and
//! `message.edit` ask [`hold::decide`] whether to hold a checked command; a held command
//! answers nothing, and the engine (`engine/review/`) hands it to each review bot in turn,
//! then runs it again with a [`ReviewPass`] (publishing it and filing its flags) or refuses
//! it with `BLOCKED`.

pub(crate) mod flags;
pub(crate) mod hold;
pub(crate) mod item;
pub(crate) mod reviewers;
pub(crate) mod state;

use zaun_community_protocol::ids::MessageId;

use crate::prelude::*;

/// The run of a held command after every review bot allowed or flagged it: it publishes
/// under the id the bots saw, and files the flags.
#[derive(Debug, Clone)]
pub(crate) struct ReviewPass {
    /// The post's id, or the edited message's.
    pub message_id: MessageId,
    /// Each flagging bot's member and its reason, in install order.
    pub flags: Vec<(MemberId, String)>,
}
