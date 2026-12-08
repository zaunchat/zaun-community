//! Custom emoji and stickers (specification §8.16, migration 0024): the catalogue rows, the
//! image a member is uploading, the stickers on messages and the images to delete (which
//! member avatars share, migration 0028).

pub mod stickers;
pub mod table;
pub mod trash;
pub mod uploads;
pub mod write;

pub use table::{bytes_used, count, get, has_hash, image, list, name_taken};
pub use write::{delete, insert, update};
