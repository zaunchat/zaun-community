//! Messages (specification §8.5): `message.send`, `.edit`, `.delete`, `.bulk_delete`,
//! `.history`, `.search`, pins and mentions.

pub(crate) mod bulk_delete;
pub(crate) mod delete;
pub(crate) mod edit;
pub(crate) mod history;
pub(crate) mod mentions;
pub(crate) mod pins;
pub(crate) mod search;
mod search_hits;
mod search_rank;
mod search_reach;
pub(crate) mod send;
