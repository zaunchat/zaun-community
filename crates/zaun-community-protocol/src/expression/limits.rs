//! Limits of custom emoji and stickers (specification §8.16, §12). A host's per-community
//! counts and byte quota are its own configuration, reported in `session.welcome.expressions`.

use crate::limits::{MAX_COMMAND, PAGE_BYTES};

/// Largest custom emoji image, bytes.
pub const EMOJI_BYTES_MAX: u64 = 64 * 1024;
/// Largest custom emoji width or height, pixels.
pub const EMOJI_SIDE_MAX: u32 = 128;
/// Largest sticker image, bytes.
pub const STICKER_BYTES_MAX: u64 = 512 * 1024;
/// Largest sticker width or height, pixels.
pub const STICKER_SIDE_MAX: u32 = 320;
/// A custom emoji's name: `[a-z0-9_]`, this many characters.
pub const EMOJI_NAME: (usize, usize) = (2, 32);
/// A sticker's name, scalars.
pub const STICKER_NAME: (usize, usize) = (2, 32);
/// A sticker's description, scalars.
pub const STICKER_DESCRIPTION: (usize, usize) = (1, 100);
/// Stickers on one message.
pub const STICKERS_PER_MESSAGE: usize = 3;
/// Bytes one `expression.upload` carries: base64url of this many bytes (62 806 characters)
/// and the envelope stay within one command envelope.
pub const UPLOAD_CHUNK_MAX: usize = 46 * 1024;
/// Image bytes one `expression.fetch` answer carries: 87 382 base64url characters, within a
/// paged response, so an answer is at most seven SimpleX messages and other frames go
/// between two answers.
pub const FETCH_BYTES: usize = 64 * 1024;
/// The largest image `expression.fetch` sends inline. A larger one (a big sticker) goes as a
/// SimpleX file from the host's one upload to the XFTP servers: inline, 80 KiB is about eight
/// SimpleX messages, each a relay round trip at the reader, while a file is two messages and
/// about six round trips to the file server, whatever its size.
pub const INLINE_MAX: u64 = 80 * 1024;
/// What every expression image file's caption starts with; the image's SHA3-256 follows.
pub const IMAGE_CAPTION_PREFIX: &str = "zaun-expression:";
/// Hashes one `expression.fetch` names.
pub const FETCH_HASHES: usize = 32;
/// The most custom emoji a host may allow per community (`[expressions] max_emojis`).
pub const EMOJIS_MAX: u32 = 250;
/// The most stickers a host may allow per community (`[expressions] max_stickers`).
pub const STICKERS_MAX: u32 = 100;

/// base64url length of `n` bytes, without padding.
const fn b64_len(n: usize) -> usize {
    (n * 4).div_ceil(3)
}

const _: () = assert!(b64_len(UPLOAD_CHUNK_MAX) + 512 < MAX_COMMAND);
const _: () = assert!(b64_len(FETCH_BYTES) + 4_096 < PAGE_BYTES);
