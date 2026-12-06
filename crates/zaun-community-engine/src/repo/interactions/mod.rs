//! `interactions` (migration 0006, specification §8.14): interactions for their 15-minute
//! life. Never exported.

mod bot_row;
mod table;

pub use bot_row::{BotRow, bot, bot_of_member, connected};
pub use table::{
    InteractionRow, delete_expired, ephemeral_source, external_waiting, get, overdue, save,
};
