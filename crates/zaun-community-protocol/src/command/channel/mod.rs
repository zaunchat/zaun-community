//! Channel commands (specification §8.2, permissions §2, §4.4). Responses are
//! [`Channel`](super::object::Channel) or `{}`.
//!
//! SPEC: §8.2 lists `channel_id` in the bodies of `channel.update`, `channel.delete` and
//! `channel.permissions.update`, while §7.1 puts it on the envelope for channel-scoped
//! commands. It is optional here; [`Command::channel_id`](super::Command::channel_id) gives
//! the body's value and the envelope layer requires one of the two (and equality if both).

mod create;
mod delete;
mod permissions;
mod reorder;
mod rules;
mod update;

pub use create::Create;
pub use delete::Delete;
pub use permissions::PermissionsUpdate;
pub use reorder::Reorder;
pub use update::Update;
