//! Attachment files at the host (specification §8.5): where they live, how a received file
//! is moved in and measured, and how one is removed. The engine only names files
//! ([`FileRef`](zaun_community_engine::transport::FileRef)); this module touches the disk.
//!
//! The folder is `<simplex dir>/zaun-attachments/` because `simplex-client` only sends files
//! from inside its own folder. A file's path is `<community b64>/<attachment b64>` below it,
//! derived from ids only, never from a name a member chose.

mod disk;
mod expressions;
mod folder;
mod prepare;
pub mod relay;
mod sending;
mod store;
#[cfg(test)]
mod tests;

pub use disk::{measure, take_in_path, upload_name};
pub use expressions::{EXPRESSIONS, ExpressionFiles, image_upload_name};
pub use folder::{FOLDER, Files};
pub use prepare::Prepares;
pub use store::Store;
