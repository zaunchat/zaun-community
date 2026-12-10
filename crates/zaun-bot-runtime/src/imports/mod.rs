//! The `zaun:bot` imports. Every call that touches the community is an ordinary protocol
//! command sent over the bot's connection ([`crate::link`]), so the engine checks it like
//! any member's; the runtime adds only the capability checks that are not permission bits.

mod access;
mod attachments;
mod audio;
mod audit;
mod automod;
mod channels;
mod community;
mod dms;
mod expressions;
mod interactions;
mod invites;
mod local;
mod messages;
mod presences;
mod reactions;
mod roles;
mod search;
mod send;
mod settings;
mod voice;
mod voice_moderation;

pub(crate) mod presence;

pub(crate) use interactions::set_commands;
pub(crate) use send::message_id;
pub(crate) use voice::voice_event;
