//! Custom emoji and stickers (specification §8.16, migration 0023): the catalogue rows, the
//! image a member is uploading, the stickers on messages and the images to delete.

pub mod stickers;
pub mod table;
pub mod trash;
pub mod uploads;

pub use table::{bytes_used, count, delete, get, has_hash, insert, list, name_taken, update};
