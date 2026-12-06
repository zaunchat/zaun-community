//! `dm_channels` and `member_settings` (migration 0008, specification §8.15).

mod settings;
mod table;

pub use settings::{bot_grants, dms_from_bots, set_dms_from_bots};
pub use table::{
    DmRow, by_pair, get, insert, mark_spoke, messages_since, open_of, opened_since, set_closed,
};
