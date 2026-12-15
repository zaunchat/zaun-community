//! The `messages` table: durable history with tombstones (specification §8.5).

pub mod events;
mod mentions;
mod parts;
pub(crate) mod read;
mod table;

pub use mentions::set_mentions;
pub use parts::set_parts;
pub use read::{page, reactions};
pub(crate) use table::{COLUMNS, decode, embeds_column, embeds_of};
pub use table::{FLAG_MENTION_EVERYONE, MessageRecord, edit, edit_sealed, get, insert, tombstone};
