//! `bots` and `bot_packages` (migration 0006, specification §8.13).

mod config;
mod packages;
mod queries;
mod row;
mod secret;
mod table;
mod wants;

pub use config::{config, retain_config, set_config, unset_config};
pub use packages::{delete_package_if_unused, package, put_package};
pub use queries::{commands_of, disable_all, mark_member, runs};
pub use row::BotRow;
pub use secret::{secret, set_secret};
pub use table::{
    all_hosted, app_installed, delete, enabled_hosted, find, get, list, of_member, save,
};
pub use wants::wants_event;
