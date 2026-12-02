//! The host's side of the frame carrier: the wire format is
//! `zaun_community_protocol::framing::app_data` (specification §5.1), re-exported here, and
//! [`send_frame`] sends one frame message with `simplex-client`.
//!
//! An official SimpleX app does not know the content type and shows [`FALLBACK_TEXT`]; a
//! client that registered [`DATA_TAG`] gets the data as an event and keeps no chat item.

use simplex_client::client::SendHandle;
use simplex_client::{ChatRef, Client};
pub use zaun_community_protocol::framing::app_data::{
    DATA_TAG, FALLBACK_TEXT, FRAME_KEY, data, frame,
};

/// Sends the frame message `frame` to the direct chat with `friend`. A client that receives
/// frames registers [`DATA_TAG`] (`ClientBuilder::data_tag`) and reads them with [`frame`].
///
/// # Errors
/// As `simplex_client::Client::send_data`.
pub fn send_frame(client: &Client, friend: i64, frame: &str) -> simplex_client::Result<SendHandle> {
    client.send_data(
        ChatRef::Direct(friend),
        DATA_TAG,
        data(frame),
        FALLBACK_TEXT,
    )
}

/// Sends the frame messages `frames` to `friend` in order, packed into as few SimpleX messages
/// as they fit uncompressed (specification §5.4; `Client::send_data_batch`).
///
/// # Errors
/// As `simplex_client::Client::send_data_batch`.
pub fn send_frames(
    client: &Client,
    friend: i64,
    frames: &[String],
) -> simplex_client::Result<SendHandle> {
    let items = frames.iter().map(|f| data(f)).collect();
    client.send_data_batch(friend, DATA_TAG, items, FALLBACK_TEXT)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn simplex_client_accepts_the_tag_and_the_data() {
        assert_eq!(
            simplex_client::chat::app_data::refusal(DATA_TAG, &data("x")),
            None
        );
        assert!(
            !simplex_client::chat::app_data::KNOWN_TAGS.contains(&DATA_TAG),
            "an official app must not take a frame for one of its own content types"
        );
    }
}
