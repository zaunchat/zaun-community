//! Community commands (specification §8.1).

mod create;
mod get;
mod icon;
mod leave;
mod picture;
mod publish;
mod rotations;
mod update;

pub use crate::limits::ROTATIONS_PAGE;
pub use create::{Create, Created};
pub use get::{Get, Info};
pub use icon::{Icon, IconGet};
pub use leave::Leave;
pub use picture::{PictureSlot, PictureUpload};
pub use publish::{DescriptorPublish, Published};
pub use rotations::{RotationPage, Rotations};
pub use update::{ProfileResponse, Update};
