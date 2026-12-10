//! Message, search, pin and reaction commands (specification §8.5). All but `message.search`
//! (community-scoped) are channel-scoped: the channel is the envelope's `channel_id` (or, for
//! `channel.pins`, the body's).

mod bulk_delete;
mod delete;
mod edit;
mod get;
mod history;
mod pin;
mod reaction;
mod rules;
mod search;
mod search_page;
pub mod search_terms;
mod send;

pub use bulk_delete::{BULK_DELETE_COMMAND_MAX, BulkDelete, BulkDeleted};
pub use delete::Delete;
pub use edit::{Edit, Sequenced};
pub use get::Get;
pub use history::{History, HistoryPage};
pub use pin::{Pin, PinnedMessage, Pins, PinsPage, Unpin};
pub use reaction::{ReactionAdd, ReactionClear, ReactionList, ReactionMembers, ReactionRemove};
pub use search::{AuthorType, HasKind, Search, SearchSort};
pub use search_page::{SearchHit, SearchPage};
pub use send::{Send, Sent};
