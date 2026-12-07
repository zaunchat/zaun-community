//! Attachments (specification §8.5): `attachment.upload` (relay-only or kept),
//! `attachment.download` and `attachment.keep`, and what the uploader and keeper hear.

pub(crate) mod download;
pub(crate) mod keep;
pub(crate) mod notify;
pub(crate) mod relay;
pub(crate) mod upload;
