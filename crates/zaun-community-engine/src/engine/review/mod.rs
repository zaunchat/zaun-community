//! Posts and edits held for review bots (specification §8.13 "Review"), the engine side.
//!
//! A held command answers nothing ([`start`]): the engine hands it to each review bot in
//! install order with [`BotEffect::Review`](crate::bot_policy::BotEffect::Review), and takes
//! each answer as [`Inbound::ReviewVerdict`](crate::transport::Inbound::ReviewVerdict)
//! ([`verdict`]). Every bot must allow (flags accumulate); the first block refuses it. A bot
//! that times out, traps, is busy or stops leaves the decision to the community's
//! `review_failure`. Once decided, [`conclude`] runs the command again to publish it (with
//! every check, so what changed while it was held counts) or records `BLOCKED`, and answers
//! the sender's original `request_id`. Nothing of a held command is stored or sequenced
//! before it is published, so a channel's order is its publish order.

mod conclude;
mod start;
mod verdict;
